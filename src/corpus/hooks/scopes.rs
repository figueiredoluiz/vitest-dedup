//! Population and closure proofs for existing hook scopes.

use super::uncertain;
use crate::framework::Registers;
use crate::inventory::{Inventory, Site, SiteKind};
use crate::lang::{NodeId, Parsed, Tree};
use crate::normal::{primitive, Normalizer, Structure};
use std::collections::{HashMap, HashSet};

/// What a suite table's rows normalization proves about its callback's population. Only a bare
/// table callee (`describe.each`/`describe.for`) reaches the proof: any other chained modifier
/// keeps the refusal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TableRows {
    /// Proven zero rows: the callback never runs, so nothing inside it registers.
    Empty,
    /// Proven at least one row: the callback runs once per row as an ordinary suite invocation.
    Populated,
    /// Unread rows, a chained modifier, or not a table: the population is unknown.
    Unproven,
}

/// A suite table's rows proof, by its registering call. Absent: not a table, or a chained shape
/// this proof does not reach.
pub(super) fn table_rows(
    found: &Inventory,
    structure: &Structure,
    parsed: &Parsed,
    normalizer: &mut Normalizer<'_>,
) -> (HashMap<NodeId, TableRows>, HashSet<NodeId>) {
    let tree = &parsed.tree;
    let members: HashMap<NodeId, NodeId> = found
        .sites
        .iter()
        .filter_map(|site| Some((site.node, site.member?)))
        .collect();
    let mut tables = HashMap::new();
    for (site, callee) in found
        .sites
        .iter()
        .filter(|site| site.kind == SiteKind::Registers(Registers::Suite))
        .filter_map(|site| Some((site, tree.child(site.node, "callee")?)))
    {
        let (modifiers, count) =
            normalizer.modifiers_with_row_limit(callee, members.get(&site.node).copied(), 0);
        // `untabled` holds every chain step outside the table; a bare table leaves only the
        // registration's root, and an inert member (`skip`, `todo`) never runs.
        let proof = match count.or_else(|| modifiers.rows.as_ref().map(Vec::len)) {
            Some(count) if !modifiers.inert && modifiers.untabled.split('.').count() <= 1 => {
                if count == 0 {
                    TableRows::Empty
                } else {
                    TableRows::Populated
                }
            }
            _ => TableRows::Unproven,
        };
        tables.insert(site.node, proof);
    }
    // Suite callbacks whose table proved empty never run, so nothing declared inside one, at any
    // depth, registers.
    let dead: HashSet<NodeId> = structure
        .suites
        .iter()
        .filter(|(_, &call)| tables.get(&call) == Some(&TableRows::Empty))
        .map(|(&scope, _)| scope)
        .collect();
    (tables, dead)
}

/// Recorded facts needed to prove the caller's lifecycle scopes closed to hidden registrations.
pub(super) struct ScopeProof<'a, 'source> {
    pub tree: &'a Tree,
    pub sites: &'a HashMap<NodeId, &'a Site>,
    pub normalizer: &'a Normalizer<'source>,
    pub admitted_calls: &'a [NodeId],
    pub tables: &'a HashMap<NodeId, TableRows>,
}

impl ScopeProof<'_, '_> {
    /// Every evaluated statement is inert or a recorded registration with inert arguments.
    pub(super) fn closed(&self, scope: Option<NodeId>) -> bool {
        let statements = match scope {
            // The caller skips proven-empty table scopes, whose callback never runs.
            Some(scope) => {
                if self
                    .tree
                    .child(scope, "body")
                    .is_none_or(|body| self.tree.kind(body) != "BlockStatement")
                {
                    return false;
                }
                self.normalizer.body_statements(scope)
            }
            None => self
                .tree
                .list(self.tree.root(), "body")
                .into_iter()
                .flatten()
                .collect(),
        };
        statements
            .into_iter()
            .all(|statement| self.statement(statement))
    }

    /// A wrapper closes only at a call the runner already admitted.
    fn statement(&self, statement: NodeId) -> bool {
        let tree = self.tree;
        if tree.kind(statement) == "ImportDeclaration"
            || self.normalizer.hook_registration_inert(statement)
        {
            return true;
        }
        let Some(call) = tree
            .child(statement, "expression")
            .map(|node| tree.inner(node))
        else {
            return false;
        };
        let Some(site) = self.sites.get(&call) else {
            return false;
        };
        if !site.chain.is_empty() {
            return self.table(site, call);
        }
        if matches!(site.kind, SiteKind::Wrapper(_)) {
            return self.admitted_calls.contains(&site.node);
        }
        inert_registration_arguments(tree, self.normalizer, call)
    }

    /// Only a suite table with a proved population and inert registration and binding closes.
    fn table(&self, site: &Site, call: NodeId) -> bool {
        let tree = self.tree;
        let rows = tree
            .child(call, "callee")
            .and_then(|callee| tree.list(callee, "arguments").into_iter().next().flatten());
        // Title formatting reads the rows, and each generated suite binds the callback again.
        // A getter on a row or a callback parameter default could register a hook.
        let callbacks_inert = tree
            .list(call, "arguments")
            .into_iter()
            .flatten()
            .map(|arg| tree.inner(arg))
            .filter(|arg| tree.is_function(*arg))
            .all(|arg| callback_parameters_inert(tree, arg));
        matches!(
            self.tables.get(&site.node),
            Some(TableRows::Empty | TableRows::Populated)
        ) && !uncertain(site)
            && rows.is_some_and(|rows| primitive_literal_rows(tree, rows))
            && callbacks_inert
            && inert_registration_arguments(tree, self.normalizer, call)
    }
}

/// A table callback's binding operation must evaluate nothing: destructuring reads the row's
/// properties, a default runs its initializer, and a computed key runs its expression — only
/// plain identifier parameters bind without any of that.
fn callback_parameters_inert(tree: &crate::lang::Tree, callback: NodeId) -> bool {
    tree.list(callback, "params")
        .into_iter()
        .flatten()
        .all(|param| tree.kind(param) == "Identifier")
}

/// Every row of the table's array is a primitive literal: a row object's properties are read
/// while Vitest formats the title, and an accessor among them can register a hook.
fn primitive_literal_rows(tree: &crate::lang::Tree, rows: NodeId) -> bool {
    tree.kind(rows) == "ArrayExpression"
        && tree
            .list(rows, "elements")
            .into_iter()
            .all(|row| row.is_some_and(|row| primitive(tree, tree.inner(row))))
}

/// Every registration argument is a function or literal the inertness proof covers: evaluating
/// anything else at registration time can hide a hook.
fn inert_registration_arguments(
    tree: &crate::lang::Tree,
    normalizer: &Normalizer<'_>,
    call: NodeId,
) -> bool {
    let arguments = tree.list(call, "arguments");
    !arguments.is_empty()
        && arguments.into_iter().all(|arg| {
            arg.is_some_and(|arg| {
                let arg = tree.inner(arg);
                (tree.is_function(arg) || tree.kind(arg) == "Literal")
                    && normalizer.hook_registration_inert(arg)
            })
        })
}
