//! Static import retention, link summaries, and import binding provenance.

use super::*;

/// Linked names shared by different spellings of the same resolved module.
type SharedExportSummaries = HashMap<PathBuf, Arc<HashMap<String, Export>>>;

impl<'s> Module<'s> {
    /// Whether a static import can survive the TypeScript transform.
    fn import_retained(&self, specifiers: &[Option<NodeId>], modules: &Modules) -> bool {
        if !self.parsed.typescript || specifiers.is_empty() {
            return true;
        }
        let tree = self.tree;
        let mut bindings = specifiers
            .iter()
            .flatten()
            .filter(|&&specifier| tree.text(specifier, "importKind") != Some("type"))
            .filter_map(|&specifier| tree.child(specifier, "local"))
            .filter_map(|local| self.declares(local));
        if bindings
            .clone()
            .any(|symbol| self.import_binding_is_read(symbol))
        {
            return true;
        }
        let emission = self.import_emission.get_or_init(|| {
            let emit = modules.emit_options(self.path, self.setting.root)?;
            let metadata = if emit.decorator_metadata && !emit.verbatim {
                self.parsed.decorator_metadata_imports()
            } else {
                HashSet::new()
            };
            Some((emit.verbatim, metadata))
        });
        emission.as_ref().is_none_or(|(verbatim, metadata)| {
            *verbatim || bindings.any(|symbol| metadata.contains(&symbol))
        })
    }

    /// A runtime read or JSX use retains the binding before any config lookup.
    fn import_binding_is_read(&self, symbol: SymbolId) -> bool {
        let tree = self.tree;
        self.parsed.jsx_imports.contains(&Some(symbol))
            || self
                .parsed
                .scopes
                .symbol(symbol)
                .references
                .iter()
                .any(|reference| {
                    reference.value
                        && reference.node.is_none_or(|node| {
                            !tree
                                .ancestors(node)
                                .any(|parent| tree.erased_declaration(parent))
                        })
                })
    }

    /// Read every module link once: the export summaries the import and export passes reuse, and
    /// what each runtime link proves about the framework receiver.
    pub(super) fn collect_links(
        &mut self,
        modules: &mut Modules,
        depth: usize,
        imports: &mut ProjectImports,
    ) {
        let tree = self.tree;
        // Keyed by the resolved module, so every spelling of one import shares its summary.
        let mut shared = SharedExportSummaries::new();
        for statement in tree.list(tree.root(), "body").into_iter().flatten() {
            let Some(source) = tree
                .child(statement, "source")
                .and_then(|source| tree.text(source, "value"))
            else {
                continue;
            };
            if self.static_link_erased(statement, source, modules) {
                self.erased_links.insert(statement);
                continue;
            }
            if self.static_link_followed(statement, source) {
                let request = ProjectImport::new(self.path, source, self.setting, depth + 1);
                let exports = modules
                    .project_exports(request, imports)
                    .map(|proof| Self::retain_linked_summary(proof, imports, modules, &mut shared));
                self.linked.insert(statement, exports);
            }
        }
        self.record_runtime_links();
    }

    /// The existing TypeScript emission proof for one source-bearing link.
    fn static_link_erased(&self, statement: NodeId, source: &str, modules: &Modules) -> bool {
        let tree = self.tree;
        let dialect = self.setting.dialect;
        match tree.kind(statement) {
            "ImportDeclaration" => {
                !dialect.is_api_module(source)
                    && !self.import_retained(&tree.list(statement, "specifiers"), modules)
            }
            // Inline types are erased by the transform. An explicit empty list
            // retains the dependency load.
            "ExportNamedDeclaration" => {
                specifiers(tree, statement).is_empty()
                    && !tree.list(statement, "specifiers").is_empty()
            }
            _ => false,
        }
    }

    /// A source link eligible to read a project export summary.
    fn static_link_followed(&self, statement: NodeId, source: &str) -> bool {
        let tree = self.tree;
        let dialect = self.setting.dialect;
        match tree.kind(statement) {
            "ImportDeclaration" => {
                tree.text(statement, "importKind") != Some("type") && !dialect.is_api_module(source)
            }
            "ExportNamedDeclaration" => {
                !type_only(tree, statement) && !dialect.api_modules.contains(&source)
            }
            "ExportAllDeclaration" => {
                !type_only(tree, statement)
                    && tree.child(statement, "exported").is_none()
                    && !dialect.api_modules.contains(&source)
            }
            _ => false,
        }
    }

    /// Read the recorded resolution once and share a summary only when the facts agree.
    fn retain_linked_summary(
        proof: ModuleExports,
        imports: &ProjectImports,
        modules: &Modules,
        shared: &mut SharedExportSummaries,
    ) -> Linked {
        // Read the resolution this call recorded before the next link replaces it.
        let admitted = imports.last_unique_relative
            && proof.safe_dependency
            && imports
                .last_resolved
                .as_deref()
                .is_some_and(|dependency| modules.transform_config_known(dependency));
        // Only an equal summary is shared: a partial one never stands for a
        // complete one.
        let resolved = imports.last_resolved.clone();
        let held = resolved.as_ref().and_then(|path| shared.get(path));
        let names = match held {
            Some(held) if Arc::ptr_eq(held, &proof.names) || **held == *proof.names => {
                Arc::clone(held)
            }
            _ => {
                #[cfg(test)]
                LINKED_SUMMARIES.with(|count| count.set(count.get() + 1));
                let names = proof.names;
                if let Some(path) = resolved {
                    shared.insert(path, Arc::clone(&names));
                }
                names
            }
        };
        Linked {
            names,
            conditional: proof.conditional,
            load_events: proof.load_events,
            receivers_tracked: proof.receivers_tracked,
            admitted,
        }
    }
}
