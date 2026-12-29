//! Positions with proved collection order for caller invocations.

use super::{returned_result_binding, ReturnedBinding};
use crate::framework::Registers;
use crate::inventory::{self, Inventory, Site, SiteKind};
use crate::lang::{self, NodeId, Parsed, Tree};
use crate::normal::titles;
use std::collections::{HashMap, HashSet};

/// Statement and site identities retained after the complete scope walk succeeds.
#[derive(Default)]
pub(super) struct Positions {
    pub top_level_statements: HashSet<NodeId>,
    pub suite_statements: HashSet<NodeId>,
    pub registrations: HashSet<NodeId>,
    pub stated: HashMap<NodeId, NodeId>,
    pub inert_statements: HashSet<NodeId>,
    pub result_sites: HashSet<NodeId>,
    pub returned_bindings: Vec<(ReturnedBinding, bool)>,
}

/// The closed sequence starts at the file root and opens only proved bare suite bodies.
pub(super) fn collect(
    parsed: &Parsed,
    found: &Inventory,
    mock_declarations: &HashSet<NodeId>,
    remaining_work: &mut usize,
) -> Option<Positions> {
    let tree = &parsed.tree;
    let statements: Vec<_> = tree
        .list(tree.root(), "body")
        .into_iter()
        .flatten()
        .collect();
    let mut walk = Walk {
        parsed,
        direct_eval: found.direct_eval,
        mock_declarations,
        prove_inert_calls: !found.direct_eval
            && found
                .sites
                .iter()
                .any(|site| matches!(site.kind, SiteKind::Wrapper(_))),
        remaining_work,
        sites: found.sites.iter().map(|site| (site.node, site)).collect(),
        positions: Positions::default(),
        suite_bodies: Vec::new(),
    };
    walk.scope(Scope {
        statements: &statements,
        top_level: true,
    })?;
    while let Some(statements) = walk.suite_bodies.pop() {
        walk.scope(Scope {
            statements: &statements,
            top_level: false,
        })?;
    }
    Some(walk.positions)
}

/// One list of collection statements and whether they execute in the module body.
#[derive(Clone, Copy)]
struct Scope<'a> {
    statements: &'a [NodeId],
    top_level: bool,
}

/// Scratch ownership for one closed-position proof.
struct Walk<'a> {
    parsed: &'a Parsed,
    direct_eval: bool,
    mock_declarations: &'a HashSet<NodeId>,
    prove_inert_calls: bool,
    remaining_work: &'a mut usize,
    sites: HashMap<NodeId, &'a Site>,
    positions: Positions,
    suite_bodies: Vec<Vec<NodeId>>,
}

impl Walk<'_> {
    /// Checks a statement list in registration order without reading or executing a helper.
    fn scope(&mut self, scope: Scope<'_>) -> Option<()> {
        let parsed = self.parsed;
        let tree = &parsed.tree;
        for &statement in scope.statements {
            if tree.kind(statement) == "ImportDeclaration" {
                continue;
            }
            if let Some(binding) = returned_result_binding(parsed, statement, self.direct_eval) {
                self.factory_binding(binding, statement, scope)?;
                continue;
            }
            let expression = statement_expression(tree, statement);
            if let Some(site) = expression.and_then(|call| self.sites.get(&call).copied()) {
                self.site(site, statement, scope.top_level)?;
                continue;
            }
            self.inert_setup(statement, expression)?;
        }
        Some(())
    }

    /// Record reached inert calls separately from registration sites and inert declarations.
    fn inert_setup(&mut self, statement: NodeId, expression: Option<NodeId>) -> Option<()> {
        if inventory::runners::inert_declaration(self.parsed, statement)
            || self.mock_declarations.contains(&statement)
        {
            return Some(());
        }
        let call = expression.filter(|_| self.prove_inert_calls)?;
        if !lang::call_completes_inertly(self.parsed, call, self.remaining_work) {
            return None;
        }
        *self.remaining_work = self
            .remaining_work
            .checked_sub(std::mem::size_of::<NodeId>())?;
        self.positions.inert_statements.insert(statement);
        Some(())
    }

    /// A factory's member invocations must follow it as expression statements in this scope.
    fn factory_binding(
        &mut self,
        binding: ReturnedBinding,
        statement: NodeId,
        scope: Scope<'_>,
    ) -> Option<()> {
        let tree = &self.parsed.tree;
        let invalid = binding.calls.iter().any(|member| {
            tree.span(member.call).start < tree.span(statement).end
                || !scope.statements.iter().any(|&candidate| {
                    statement_expression(tree, candidate)
                        .is_some_and(|expression| expression == tree.inner(member.call))
                })
        });
        if invalid {
            return None;
        }
        *self.remaining_work = self
            .remaining_work
            .checked_sub(std::mem::size_of::<NodeId>())?;
        self.positions.registrations.insert(binding.factory_call);
        self.positions.result_sites.insert(binding.factory_call);
        self.positions
            .result_sites
            .extend(binding.calls.iter().map(|member| member.call));
        self.positions
            .returned_bindings
            .push((binding, !scope.top_level));
        Some(())
    }

    /// Records an inventoried statement and queues a suite body only after its scope proof.
    fn site(&mut self, site: &Site, statement: NodeId, top_level: bool) -> Option<()> {
        self.positions.registrations.insert(site.node);
        self.positions.stated.insert(site.node, statement);
        if top_level {
            self.positions.top_level_statements.insert(statement);
        } else {
            self.positions.suite_statements.insert(statement);
        }
        if matches!(site.kind, SiteKind::Registers(Registers::Suite)) {
            self.suite_bodies.push(suite_body(self.parsed, site)?);
        }
        Some(())
    }
}

/// The owned expression only when the statement directly evaluates it.
fn statement_expression(tree: &Tree, statement: NodeId) -> Option<NodeId> {
    if tree.kind(statement) != "ExpressionStatement" {
        return None;
    }
    tree.child(statement, "expression")
        .map(|node| tree.inner(node))
}

/// Collection may enter only a named bare suite with a synchronous parameterless block.
fn suite_body(parsed: &Parsed, site: &Site) -> Option<Vec<NodeId>> {
    let tree = &parsed.tree;
    if !site.chain.is_empty() || titles::title(parsed, site.node).is_none() {
        return None;
    }
    // Extra arguments and parameter defaults can execute before collection enters the body.
    let arguments = tree.list(site.node, "arguments");
    let [_, Some(callback)] = arguments.as_slice() else {
        return None;
    };
    let callback = tree.inner(*callback);
    if !tree.is_function(callback) {
        return None;
    }
    let body = tree.synchronous_body_without_parameters(callback)?;
    (tree.kind(body) == "BlockStatement")
        .then(|| tree.list(body, "body").into_iter().flatten().collect())
}
