//! Setup context derived from recorded registrations and their surrounding statements.

use super::{inventory, lang, Registers, SiteKind};
use crate::lang::{NodeId, Tree};
use crate::normal::{Normalizer, Structure};
use std::collections::{HashMap, HashSet};
use std::path::Path;

pub(super) struct Input<'a> {
    pub tree: &'a Tree,
    pub found: &'a inventory::Inventory,
    pub structure: &'a Structure,
    pub admitted: &'a HashSet<NodeId>,
    pub caller_hooks_proved: bool,
    pub inert_statements: Option<&'a HashSet<NodeId>>,
    pub path: &'a Path,
    pub root: &'a Path,
    pub sources: &'a lang::Sources,
}

pub(super) struct SetupContexts {
    pub ambient_nodes: HashMap<Option<NodeId>, Vec<NodeId>>,
    pub suites: HashMap<Option<NodeId>, String>,
    pub module: String,
}

impl SetupContexts {
    pub(super) fn for_suite_frame(
        &self,
        tree: &Tree,
        normalizer: &mut Normalizer<'_>,
        _work: &mut super::table_frames::TableWork,
    ) -> HashMap<Option<NodeId>, String> {
        self.ambient_nodes
            .iter()
            .map(|(scope, nodes)| {
                #[cfg(test)]
                {
                    _work.frame_contexts_normalized += 1;
                }
                let mut nodes = nodes.clone();
                nodes.sort_by_key(|&node| tree.span(node).start);
                nodes.dedup();
                let context = nodes
                    .into_iter()
                    .map(|node| normalizer.of(node))
                    .collect::<Vec<_>>()
                    .join(";");
                (*scope, context)
            })
            .collect()
    }
}

impl Input<'_> {
    /// Keep the closed caller's proved no-effect statements out of setup context.
    fn inert(&self, normalizer: &Normalizer<'_>, statement: NodeId) -> bool {
        self.inert_statements
            .is_some_and(|statements| statements.contains(&statement))
            || inert(normalizer, self.tree, statement)
    }

    /// Only a completed caller proof replaces its hook syntax with the shared lifecycle identity.
    fn proved_hook(&self, kind: SiteKind) -> bool {
        self.caller_hooks_proved && matches!(kind, SiteKind::Registers(Registers::Hook(_)))
    }

    /// Select only the complete expression or sole initializer of a statement.
    fn registration_call(&self, statement: NodeId) -> Option<NodeId> {
        let tree = self.tree;
        let expression = match tree.kind(statement) {
            "ExpressionStatement" => tree.child(statement, "expression"),
            "VariableDeclaration" => match tree.list(statement, "declarations").as_slice() {
                [Some(declaration)] => tree.child(*declaration, "init"),
                _ => None,
            },
            _ => None,
        };
        expression.map(|expression| tree.inner(expression))
    }

    /// Read a completed registration call without discarding a surrounding loop or sequence.
    fn registration(&self, statement: NodeId) -> bool {
        let Some(call) = self.registration_call(statement) else {
            return false;
        };
        self.admitted.contains(&call)
            || (self.tree.kind(statement) == "ExpressionStatement"
                && self.found.sites.iter().any(|site| {
                    site.node == call
                        && (self.proved_hook(site.kind)
                            || matches!(
                                site.kind,
                                SiteKind::Registers(
                                    Registers::Test | Registers::Suite | Registers::Bench
                                )
                            ))
                }))
    }
}

pub(super) fn collect(input: Input<'_>, normalizer: &mut Normalizer<'_>) -> SetupContexts {
    let ambient = ambient_statements(&input, normalizer);
    let ambient_nodes = ambient.clone();
    let mut suites = HashMap::new();
    for (scope, mut statements) in ambient {
        statements.sort_by_key(|&statement| input.tree.span(statement).start);
        statements.dedup();
        let normal: Vec<String> = statements
            .into_iter()
            .map(|statement| normalizer.of(statement))
            .collect();
        suites.insert(scope, normal.join(";"));
    }
    let module = module_context(&input, normalizer);
    SetupContexts {
        ambient_nodes,
        suites,
        module,
    }
}

/// Hook and wrapper statements, plus executable suite-body setup.
fn ambient_statements(
    input: &Input<'_>,
    normalizer: &Normalizer<'_>,
) -> HashMap<Option<NodeId>, Vec<NodeId>> {
    let mut ambient: HashMap<Option<NodeId>, Vec<NodeId>> = HashMap::new();
    for site in input.found.sites.iter().filter(|site| {
        !input.admitted.contains(&site.node)
            && !input.proved_hook(site.kind)
            && matches!(
                site.kind,
                SiteKind::Registers(Registers::Hook(_)) | SiteKind::Wrapper(_)
            )
    }) {
        let Some(suites) = normalizer.suites_around(site.node) else {
            continue;
        };
        let scope = suites.last().copied();
        if let Some(statement) = normalizer.statement_in(site.node, scope) {
            ambient.entry(scope).or_default().push(statement);
        }
    }
    for &suite in input.structure.suites.keys() {
        for statement in normalizer.body_statements(suite) {
            if !input.inert(normalizer, statement) && !input.registration(statement) {
                ambient.entry(Some(suite)).or_default().push(statement);
            }
        }
    }
    ambient
}

/// Top-level effects, including the resolved identities of bare imports.
fn module_context(input: &Input<'_>, normalizer: &mut Normalizer<'_>) -> String {
    let tree = input.tree;
    let mut module_context = String::new();
    for statement in tree.list(tree.root(), "body").into_iter().flatten() {
        // A mock Vitest does not hoist runs here, after the static imports, whichever binding
        // spells it: it is its canonical callee and arguments, apart from a hoisted `vi.mock`.
        if let Some(mock) = input
            .found
            .in_place_mocks
            .iter()
            .find(|mock| mock.statement == statement)
        {
            append_mock(&mut module_context, tree, mock, normalizer);
            continue;
        }
        let kind = tree.kind(statement);
        let acts = !input.inert(normalizer, statement) && !input.registration(statement);
        let bare_import =
            kind == "ImportDeclaration" && tree.list(statement, "specifiers").is_empty();
        if acts || bare_import {
            module_context.push_str(&normalizer.of(statement));
            // What a bare import runs is the file it resolves to, not its spelling.
            if let Some(source) = tree
                .child(statement, "source")
                .and_then(|source| tree.text(source, "value"))
                .filter(|_| bare_import)
            {
                module_context.push_str(&input.sources.module_key(input.path, source, input.root));
            }
            module_context.push(';');
        }
    }
    module_context
}

fn append_mock(
    module_context: &mut String,
    tree: &Tree,
    mock: &inventory::InPlaceMock,
    normalizer: &mut Normalizer<'_>,
) {
    // The target is read from this file's directory, as a dynamic import's is.
    let arguments: Vec<String> = tree
        .list(mock.call, "arguments")
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(index, argument)| {
            let form = normalizer.of(argument);
            match (index == 0)
                .then(|| normalizer.importer_directory())
                .flatten()
            {
                Some(directory) => format!("(from {directory:?} {form})"),
                None => form,
            }
        })
        .collect();
    module_context.push_str("inplace:");
    module_context.push_str(&mock.callee);
    module_context.push('(');
    module_context.push_str(&arguments.join(","));
    module_context.push_str(");");
}

/// Whether reaching `statement` runs nothing: a function, type or import with bindings, or a
/// declaration whose initializers create nothing, or control flow over primitives that ends where
/// it started (see [`Normalizer::completes_inertly`]). A class runs its decorators, computed keys
/// and static members when declared, so it acts.
fn inert(normalizer: &Normalizer, tree: &lang::Tree, statement: NodeId) -> bool {
    match tree.kind(statement) {
        "FunctionDeclaration"
        | "TSInterfaceDeclaration"
        | "TSTypeAliasDeclaration"
        | "TSDeclareFunction"
        | "EmptyStatement" => true,
        "ImportDeclaration" => !tree.list(statement, "specifiers").is_empty(),
        "VariableDeclaration" | "TSEnumDeclaration" => !normalizer.creates(statement),
        "ExportNamedDeclaration" => tree
            .child(statement, "declaration")
            .is_none_or(|declaration| inert(normalizer, tree, declaration)),
        _ => normalizer.completes_inertly(statement),
    }
}
