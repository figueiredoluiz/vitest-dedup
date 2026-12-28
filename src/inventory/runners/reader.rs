//! Bounded reads of a runner's export and eagerly evaluated module closure.

use super::{
    exported, inert_declaration, retained_module_bytes, Export, Parameter, Refusal,
    ResolvedTemplate, ReturnedTemplate, TemplateRequest,
};
use crate::inventory::{
    reading, runner_setup_access, Input, Inventory, Modules, Setting, MAX_IMPORT_SOURCE_BYTES,
};
use crate::lang::{self, NodeId, Parsed, Sources};
use crate::memory::HeapBytes;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

impl ReturnedTemplate<Parameter> {
    /// Estimate the owned construction proof retained between invocations.
    pub(crate) fn retained_bytes(&self) -> usize {
        let Self {
            path,
            source,
            parsed,
            function: _,
            parameters,
            object: _,
            setup,
            work: _,
            dependencies,
            resolution_depth: _,
            dependency_bytes,
        } = self;
        std::mem::size_of::<Self>()
            + retained_module_bytes(path, source, parsed)
            + parameters.heap_bytes()
            + setup.capacity() * std::mem::size_of::<NodeId>()
            + dependencies.heap_bytes()
            + dependency_bytes.heap_bytes()
    }
}

/// Resolve source and linkage with an optional caller-owned parse allowance.
pub(super) fn resolved_template_with_read_budget(
    request: TemplateRequest<'_>,
    remaining: Option<&mut usize>,
) -> Result<ResolvedTemplate, Refusal> {
    Reader {
        sources: request.sources,
        setting: request.setting,
        checked: HashSet::new(),
        active: HashSet::new(),
        read_paths: HashSet::new(),
        read_sizes: HashMap::new(),
        bytes: 0,
        visits: 0,
        remaining,
    }
    .resolve(request.path, request.export)
}

/// One bounded reader for an import closure; its scratch trees never join the retained corpus.
struct Reader<'a> {
    sources: &'a Sources,
    setting: Setting<'a>,
    checked: HashSet<PathBuf>,
    active: HashSet<PathBuf>,
    read_paths: HashSet<PathBuf>,
    read_sizes: HashMap<PathBuf, usize>,
    bytes: usize,
    visits: usize,
    remaining: Option<&'a mut usize>,
}

impl Reader<'_> {
    /// Walks export hops in order, checking each module before reading its export fact.
    fn resolve(mut self, path: &Path, export: &str) -> Result<ResolvedTemplate, Refusal> {
        let mut at = (path.to_path_buf(), export.to_owned());
        let mut hops = HashSet::new();
        for depth in 1..=8 {
            if !hops.insert(at.clone()) {
                return Err(Refusal::Export);
            }
            let (source, parsed) = self.read(&at.0)?;
            self.module(&at.0, &source, &parsed)?;
            match exported(&parsed, &at.1)? {
                Export::Here(function) => {
                    let (found, inventory_source_local) =
                        self.inventory(&at.0, &source, &parsed)?;
                    return Ok(ResolvedTemplate {
                        path: at.0,
                        source,
                        parsed,
                        function,
                        found,
                        inventory_source_local,
                        dependencies: self.checked,
                        resolution_depth: depth,
                        dependency_bytes: self.read_sizes,
                    });
                }
                Export::From(specifier, name) => {
                    at = (
                        self.sources
                            .resolve(&at.0, &specifier, self.setting.root)
                            .ok_or(Refusal::Source)?,
                        name,
                    );
                }
            }
        }
        Err(Refusal::Limit)
    }

    /// Collects the inventory under the caller's remaining source allowance.
    fn inventory(
        &mut self,
        path: &Path,
        source: &str,
        parsed: &Parsed,
    ) -> Result<(Inventory, bool), Refusal> {
        let mut modules = Modules::with_sources(self.sources.clone());
        let source_limit = self
            .remaining
            .as_deref()
            .copied()
            .unwrap_or(MAX_IMPORT_SOURCE_BYTES);
        let input = Input::new(path, source, parsed, self.setting);
        let found = reading::read(input, &mut modules, source_limit);
        if let Some(remaining) = self.remaining.as_deref_mut() {
            *remaining = remaining
                .checked_sub(modules.work.bytes)
                .ok_or(Refusal::Limit)?;
        }
        if found.import_limit.is_some() {
            return Err(Refusal::Limit);
        }
        let source_local = modules.work.prior_analyses == 0 && !modules.work.source_view_read.get();
        Ok((found, source_local))
    }

    /// Read only from the selected authority, refusing recovered parse errors too.
    fn read(&mut self, path: &Path) -> Result<(String, Parsed), Refusal> {
        let source = self.sources.read(path).ok_or(Refusal::Source)?;
        if self.read_paths.insert(path.to_path_buf()) {
            self.read_sizes.insert(path.to_path_buf(), source.len());
            self.bytes = self.bytes.saturating_add(source.len());
            if self.bytes > 8 * 1024 * 1024 {
                return Err(Refusal::Limit);
            }
        }
        if let Some(remaining) = self.remaining.as_deref_mut() {
            *remaining = remaining.checked_sub(source.len()).ok_or(Refusal::Limit)?;
        }
        let parsed = lang::parse_project(path, &source, self.sources, self.setting.root)
            .map_err(|_| Refusal::Parse)?;
        if parsed.parse_errors != 0 {
            return Err(Refusal::Parse);
        }
        Ok((source, parsed))
    }

    /// Prove the eagerly evaluated module closure inert; a cycle cannot borrow an unfinished proof.
    fn module(&mut self, path: &Path, source: &str, parsed: &Parsed) -> Result<(), Refusal> {
        if self.checked.contains(path) {
            return Ok(());
        }
        if runner_setup_access(Input::new(path, source, parsed, self.setting)) {
            return Err(Refusal::ModuleEffects);
        }
        self.visits += 1;
        if self.visits > 64 {
            return Err(Refusal::Limit);
        }
        if !self.active.insert(path.to_path_buf()) {
            return Err(Refusal::ModuleEffects);
        }
        let module = LoadedModule { path, parsed };
        let tree = &parsed.tree;
        for statement in tree.list(tree.root(), "body").into_iter().flatten() {
            self.module_statement(module, statement)?;
        }
        self.active.remove(path);
        self.checked.insert(path.to_path_buf());
        Ok(())
    }

    /// Checks a statement's runtime link or its declaration after dropping type-only syntax.
    fn module_statement(
        &mut self,
        module: LoadedModule<'_>,
        statement: NodeId,
    ) -> Result<(), Refusal> {
        let tree = &module.parsed.tree;
        let kind = tree.kind(statement);
        if tree.text(statement, "importKind") == Some("type")
            || tree.text(statement, "exportKind") == Some("type")
        {
            return Ok(());
        }
        if matches!(kind, "ImportDeclaration" | "ExportNamedDeclaration") {
            if self.link_dependency(module, statement)? {
                return Ok(());
            }
            if kind == "ExportNamedDeclaration" {
                local_exports_link(module.parsed, statement)?;
            }
        }
        let declaration = if matches!(kind, "ExportNamedDeclaration" | "ExportDefaultDeclaration") {
            tree.child(statement, "declaration")
        } else {
            Some(statement)
        };
        if declaration.is_some_and(|node| !inert_declaration(module.parsed, node)) {
            return Err(Refusal::ModuleEffects);
        }
        Ok(())
    }

    /// Checks the runtime dependency and every binding eagerly linked by this statement.
    fn link_dependency(
        &mut self,
        module: LoadedModule<'_>,
        statement: NodeId,
    ) -> Result<bool, Refusal> {
        let tree = &module.parsed.tree;
        let Some(source) = tree
            .child(statement, "source")
            .and_then(|node| tree.text(node, "value"))
        else {
            return Ok(false);
        };
        let Some(runtime) = runtime_specifiers(tree, statement) else {
            return Ok(true);
        };
        if self.setting.dialect.is_api_module(source) {
            return Ok(true);
        }
        let target = self
            .sources
            .resolve(module.path, source, self.setting.root)
            .ok_or(Refusal::Source)?;
        let (source, dependency) = self.read(&target)?;
        self.module(&target, &source, &dependency)?;
        let loaded = LoadedModule {
            path: &target,
            parsed: &dependency,
        };
        let kind = tree.kind(statement);
        for specifier in runtime {
            let name = dependency_export(tree, kind, specifier)?;
            self.export_exists(loaded, &name, 0)?;
        }
        Ok(true)
    }

    /// A re-export must actually link, even when the selected callable uses another export.
    fn export_exists(
        &mut self,
        module: LoadedModule<'_>,
        name: &str,
        depth: usize,
    ) -> Result<(), Refusal> {
        if depth >= 8 {
            return Err(Refusal::Limit);
        }
        match exported(module.parsed, name)? {
            Export::Here(_) => Ok(()),
            Export::From(source, name) => {
                if self.setting.dialect.is_api_module(&source) {
                    return (self.setting.dialect.registration(&name).is_some()
                        || self
                            .setting
                            .dialect
                            .assertions
                            .iter()
                            .any(|entry| entry.name == name))
                    .then_some(())
                    .ok_or(Refusal::Export);
                }
                let target = self
                    .sources
                    .resolve(module.path, &source, self.setting.root)
                    .ok_or(Refusal::Source)?;
                if !self.checked.contains(&target) {
                    return Err(Refusal::ModuleEffects);
                }
                let (_, dependency) = self.read(&target)?;
                self.export_exists(
                    LoadedModule {
                        path: &target,
                        parsed: &dependency,
                    },
                    &name,
                    depth + 1,
                )
            }
        }
    }
}

/// Drops type-only specifiers, retaining a real import whose binding list was empty.
fn runtime_specifiers(tree: &lang::Tree, statement: NodeId) -> Option<Vec<NodeId>> {
    let specifiers = tree.list(statement, "specifiers");
    let has_bindings = !specifiers.is_empty();
    let runtime: Vec<_> = specifiers
        .into_iter()
        .flatten()
        .filter(|&specifier| {
            tree.text(specifier, "importKind") != Some("type")
                && tree.text(specifier, "exportKind") != Some("type")
        })
        .collect();
    (!has_bindings || !runtime.is_empty()).then_some(runtime)
}

/// A specific parsed module retains its path for resolving subsequent export hops.
#[derive(Clone, Copy)]
struct LoadedModule<'a> {
    path: &'a Path,
    parsed: &'a Parsed,
}

/// Names the export that must link for an import or named re-export specifier.
fn dependency_export(tree: &lang::Tree, kind: &str, specifier: NodeId) -> Result<String, Refusal> {
    let field = match (kind, tree.kind(specifier)) {
        ("ImportDeclaration", "ImportDefaultSpecifier") => return Ok("default".to_owned()),
        ("ImportDeclaration", "ImportSpecifier") => "imported",
        ("ImportDeclaration", _) => return Err(Refusal::Export),
        _ => "local",
    };
    let node = tree.child(specifier, field).ok_or(Refusal::Export)?;
    Ok(lang::export_name(tree, node))
}

/// Records that each local runtime export names a declared top-level binding.
fn local_exports_link(parsed: &Parsed, statement: NodeId) -> Result<(), Refusal> {
    let tree = &parsed.tree;
    for specifier in tree.list(statement, "specifiers").into_iter().flatten() {
        if tree.text(specifier, "exportKind") == Some("type") {
            continue;
        }
        let local = tree.child(specifier, "local").ok_or(Refusal::Export)?;
        if parsed
            .scopes
            .top_level(&lang::export_name(tree, local))
            .is_none()
        {
            return Err(Refusal::Export);
        }
    }
    Ok(())
}
