//! Closure checks after all invocations have an admitted result.

use super::Candidate;
use crate::framework::Registers;
use crate::inventory::{Inventory, Site, SiteKind};
use crate::lang::{Declaration, NodeId, Parsed, SymbolId, Tree};
use std::collections::{HashMap, HashSet};

/// Only a finite caller inventory without uncontrolled load or setup effects opens the batch.
pub(super) fn can_expand(parsed: &Parsed, found: &Inventory) -> bool {
    parsed.parse_errors == 0
        && !found.runner_setup_access
        && found.sites.len() <= 2000
        && found.loads.is_empty()
        && found.escapes.is_empty()
        && found.sites.iter().all(|site| {
            matches!(
                site.kind,
                SiteKind::Registers(Registers::Test | Registers::Suite | Registers::Hook(_))
                    | SiteKind::Wrapper(_)
            )
        })
}

/// Caller test titles must evaluate inertly, even when rendering exceeds the normal title cap.
pub(super) fn titles(batch: &mut Candidate<'_>, templates: &HashSet<NodeId>) -> Option<()> {
    for site in batch.found.sites.iter().filter(|site| {
        site.kind == SiteKind::Registers(Registers::Test) && !templates.contains(&site.node)
    }) {
        batch.check_title(site)?;
    }
    Some(())
}

/// Close both dependency and local-helper links before publishing any expansion.
pub(super) fn complete(
    batch: &Candidate<'_>,
    run: &super::Run,
    calls: &[&Site],
    templates: &HashSet<NodeId>,
) -> Option<()> {
    imports(batch, run)?;
    helpers(batch, calls, templates)
}

/// Every runtime dependency must already have a proof, even when its binding is unused.
fn imports(batch: &Candidate<'_>, run: &super::Run) -> Option<()> {
    let module = batch.module;
    let tree = &module.parsed.tree;
    let setting = batch.planner.setting;
    for statement in tree
        .list(tree.root(), "body")
        .into_iter()
        .flatten()
        .filter(|&node| {
            tree.kind(node) == "ImportDeclaration" && tree.text(node, "importKind") != Some("type")
        })
    {
        let specifier = tree
            .child(statement, "source")
            .and_then(|node| tree.text(node, "value"))?;
        if setting.dialect.is_api_module(specifier) {
            continue;
        }
        let target = run.sources.resolve(module.path, specifier, setting.root)?;
        if !batch.planner.checked.contains(&target) {
            return None;
        }
        bindings_link(module.parsed, statement, &batch.checked_bindings)?;
    }
    Some(())
}

/// Every runtime binding in the linked import must be one the planner checked.
fn bindings_link(parsed: &Parsed, statement: NodeId, checked: &HashSet<SymbolId>) -> Option<()> {
    let tree = &parsed.tree;
    for specifier in tree.list(statement, "specifiers").into_iter().flatten() {
        if tree.text(specifier, "importKind") == Some("type") {
            continue;
        }
        let local = tree.child(specifier, "local")?;
        let symbol = parsed.scopes.symbol_at(tree.span(local).start)?;
        if !checked.contains(&symbol) {
            return None;
        }
    }
    Some(())
}

/// Every registering helper must be called through an admitted site and initialized on time.
fn helpers(batch: &Candidate<'_>, calls: &[&Site], templates: &HashSet<NodeId>) -> Option<()> {
    let parsed = batch.module.parsed;
    let tree = &parsed.tree;
    let callees = callee_positions(batch, calls);
    let first_call = first_module_call(batch, calls);
    for (&symbol, helper) in &batch.helpers {
        let binding = parsed.scopes.symbol(symbol);
        let registers = templates
            .iter()
            .any(|&site| tree.span(helper.function).contains(tree.span(site)))
            || binding
                .references
                .iter()
                .any(|reference| callees.contains(&reference.span.start));
        if !registers {
            continue;
        }
        if binding
            .references
            .iter()
            .any(|reference| reference.write || !callees.contains(&reference.span.start))
        {
            return None;
        }
        if first_call.is_some_and(|first| !initialized_for_call(parsed, helper, first)) {
            return None;
        }
    }
    Some(())
}

/// Both direct and helper-internal wrapper callees are known positions, never arbitrary value reads.
fn callee_positions(batch: &Candidate<'_>, calls: &[&Site]) -> HashSet<u32> {
    let tree = &batch.module.parsed.tree;
    let admitted_callees: HashSet<_> = calls
        .iter()
        .filter_map(|site| tree.child(site.node, "callee"))
        .chain(
            batch
                .positions
                .returned_bindings
                .iter()
                .filter_map(|(binding, _)| tree.child(binding.factory_call, "callee")),
        )
        .map(|callee| tree.span(tree.inner(callee)).start)
        .collect();
    let helper_callees: HashSet<_> = batch
        .found
        .sites
        .iter()
        .filter(|site| matches!(site.kind, SiteKind::Wrapper(_)))
        .filter(|site| {
            batch
                .helpers
                .values()
                .any(|helper| tree.span(helper.function).contains(tree.span(site.node)))
        })
        .filter_map(|site| tree.child(site.node, "callee"))
        .map(|callee| tree.span(tree.inner(callee)).start)
        .collect();
    admitted_callees.union(&helper_callees).copied().collect()
}

/// Only module-body calls run before the caller finishes initializing its declarations.
fn first_module_call(batch: &Candidate<'_>, calls: &[&Site]) -> Option<u32> {
    let tree = &batch.module.parsed.tree;
    let positions = &batch.positions;
    calls
        .iter()
        .filter(|site| {
            positions
                .stated
                .get(&site.node)
                .is_some_and(|statement| positions.top_level_statements.contains(statement))
        })
        .map(|call| tree.span(call.node).start)
        .chain(
            positions
                .returned_bindings
                .iter()
                .filter(|(_, in_suite)| !in_suite)
                .map(|(binding, _)| tree.span(binding.factory_call).start),
        )
        .min()
}

/// The const helper and every top-level value it reads must initialize before the early call.
fn initialized_for_call(parsed: &Parsed, helper: &Helper, first_call: u32) -> bool {
    let tree = &parsed.tree;
    if helper.constant && tree.span(helper.statement).end > first_call {
        return false;
    }
    let span = tree.span(helper.function);
    !parsed.scopes.symbols().any(|read| {
        let declared = parsed.scopes.symbol(read);
        declared.top_level
            && matches!(
                declared.declaration,
                Declaration::Variable(_) | Declaration::Class(_)
            )
            && declared
                .references
                .iter()
                .any(|reference| span.contains(reference.span))
            && parsed
                .scopes
                .declaration_node(read)
                .and_then(|node| top_level_statement(tree, node))
                .is_none_or(|statement| tree.span(statement).end > first_call)
    })
}

/// The module-body statement holding the given node.
fn top_level_statement(tree: &Tree, node: NodeId) -> Option<NodeId> {
    std::iter::once(node)
        .chain(tree.ancestors(node))
        .find(|&ancestor| tree.parent(ancestor) == Some(tree.root()))
}

/// A top-level function a call in the same file can run: a `function` declaration, or a `const`
/// bound to a function or arrow.
pub(super) struct Helper {
    /// The function the call runs.
    pub(super) function: NodeId,
    /// The top-level statement declaring it.
    statement: NodeId,
    /// Whether it is a `const`, which is not initialized until its statement runs.
    constant: bool,
}

/// The module's same-file helpers, by their binding.
pub(super) fn local_helpers(parsed: &Parsed) -> HashMap<SymbolId, Helper> {
    let tree = &parsed.tree;
    let mut helpers = HashMap::new();
    for statement in tree.list(tree.root(), "body").into_iter().flatten() {
        let (id, function, constant) = match tree.kind(statement) {
            "FunctionDeclaration" => (tree.child(statement, "id"), Some(statement), false),
            "VariableDeclaration" if tree.text(statement, "kind") == Some("const") => {
                match tree.list(statement, "declarations").as_slice() {
                    [Some(declarator)] => (
                        tree.child(*declarator, "id"),
                        tree.child(*declarator, "init")
                            .map(|init| tree.inner(init))
                            .filter(|&init| tree.is_function(init)),
                        true,
                    ),
                    _ => continue,
                }
            }
            _ => continue,
        };
        let (Some(id), Some(function)) = (id, function) else {
            continue;
        };
        if tree.kind(id) != "Identifier" {
            continue;
        }
        if let Some(symbol) = parsed.scopes.symbol_at(tree.span(id).start) {
            helpers.insert(
                symbol,
                Helper {
                    function,
                    statement,
                    constant,
                },
            );
        }
    }
    helpers
}
