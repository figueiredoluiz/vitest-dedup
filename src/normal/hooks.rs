//! A bounded proof that repeating a synchronous hook adds no effect.

mod lifecycle;
mod ownership;

use super::Normalizer;
use crate::lang::{Declaration, NodeId, Span, SymbolId};
use std::collections::HashSet;

/// One callback whose execution cannot establish the absence of deferred work.
pub(super) struct DeferredCallback {
    span: Span,
    hook_scopes: Vec<Option<Span>>,
}

impl Normalizer<'_> {
    /// A removed hook must not shift deferred work visible to any callback in its lifecycle.
    pub fn hook_scheduling_safe(&mut self, scope: Option<NodeId>) -> bool {
        let scope = scope.map(|scope| self.tree.span(scope));
        !self.deferred_callbacks().iter().any(|callback| {
            scope.is_none_or(|scope| {
                scope.contains(callback.span)
                    || callback
                        .hook_scopes
                        .iter()
                        .any(|outer| outer.is_none_or(|outer| outer.contains(scope)))
            })
        })
    }

    /// Only the registrations actually reached by this invocation contribute scheduling facts.
    pub fn runner_scheduling_safe(&mut self, sites: &[NodeId]) -> bool {
        let sites: Vec<_> = sites.iter().map(|site| self.tree.span(*site)).collect();
        !self
            .deferred_callbacks()
            .iter()
            .any(|callback| sites.iter().any(|site| site.contains(callback.span)))
    }

    /// Read each runtime callback once; scope queries never repeat joins over the module's hooks.
    fn deferred_callbacks(&mut self) -> &[DeferredCallback] {
        if self.hook_scheduling.is_none() {
            let tree = self.tree;
            let runtime: HashSet<_> = self.structure.run_time.iter().copied().collect();
            let hooks = self.structure.hook_scopes();
            let deferred = tree
                .nodes()
                .filter(|node| tree.is_function(*node) && runtime.contains(&tree.span(*node)))
                .filter(|callback| {
                    std::iter::once(*callback)
                        .chain(tree.descendants(*callback))
                        .any(|node| self.hook_node_is_deferred(node, &runtime))
                })
                .map(|callback| DeferredCallback {
                    span: tree.span(callback),
                    hook_scopes: hooks.get(&tree.span(callback)).cloned().unwrap_or_default(),
                })
                .collect();
            self.hook_scheduling = Some(deferred);
        }
        self.hook_scheduling
            .as_deref()
            .expect("callback facts initialized")
    }

    /// Classify one visited node without changing callback traversal or cache ownership.
    fn hook_node_is_deferred(&self, node: NodeId, runtime: &HashSet<Span>) -> bool {
        let tree = self.tree;
        match tree.kind(node) {
            "AwaitExpression"
            | "YieldExpression"
            | "ImportExpression"
            | "NewExpression"
            | "TaggedTemplateExpression"
            | "SpreadElement" => true,
            "CallExpression" | "MemberExpression" => !self.synchronous_assertion_node(node),
            _ if tree.is_function(node) => {
                tree.flag(node, "async")
                    || tree.flag(node, "generator")
                    || !runtime.contains(&tree.span(node))
            }
            "Property" => {
                tree.text(node, "kind").is_some_and(|kind| kind != "init")
                    || tree.flag(node, "computed")
            }
            _ => false,
        }
    }

    /// Canonical state transformations, or no proof. Lexical writes retain exact binding identity.
    pub fn hook_effects(&mut self, callback: NodeId) -> Option<String> {
        let tree = self.tree;
        let dynamic = *self.hook_eval.get_or_insert_with(|| {
            tree.nodes().any(|node| {
                tree.kind(node) == "Identifier"
                    && tree.text(node, "name") == Some("eval")
                    && self.scopes.is_global_at(tree.span(node).start)
            })
        });
        if dynamic {
            return None;
        }
        let body = tree.synchronous_body_without_parameters(callback)?;
        let statements = if tree.kind(body) == "BlockStatement" {
            tree.list(body, "body")
                .into_iter()
                .collect::<Option<Vec<_>>>()?
        } else {
            vec![body]
        };
        let mut effects = Vec::new();
        for statement in statements {
            effects.push(self.hook_statement_effect(callback, statement)?);
        }
        (!effects.is_empty()).then(|| serde_json::to_string(&effects).expect("strings serialize"))
    }

    /// Read a single plain assignment before proving its lexical write effect.
    fn hook_statement_effect(&mut self, callback: NodeId, statement: NodeId) -> Option<String> {
        let tree = self.tree;
        let expression = if tree.kind(statement) == "ExpressionStatement" {
            tree.child(statement, "expression")?
        } else {
            statement
        };
        let expression = tree.inner(expression);
        if tree.kind(expression) != "AssignmentExpression"
            || tree.text(expression, "operator") != Some("=")
        {
            return None;
        }
        let target = tree.inner(tree.child(expression, "left")?);
        if tree.kind(target) != "Identifier" {
            return None;
        }
        let value = tree.inner(tree.child(expression, "right")?);
        self.lexical_write_effect(callback, target, value)
    }

    /// An overwrite of one lexical cell, or no proof.
    fn lexical_write_effect(
        &mut self,
        callback: NodeId,
        target: NodeId,
        value: NodeId,
    ) -> Option<String> {
        let tree = self.tree;
        let symbol = self.lexical_cell(callback, target, value)?;
        let raw = tree.text(value, "raw")?;
        let fixed = if let Some(value) = self.hook_writes.get(&symbol) {
            value.as_deref() == Some(raw)
        } else {
            let value = self.hook_write_value(symbol);
            let fixed = value.as_deref() == Some(raw);
            self.hook_writes.insert(symbol, value);
            fixed
        };
        fixed.then(|| format!("write:{symbol:?}:{raw}"))
    }

    /// A primitive overwrite of an outer runtime let has no setter or callback-local identity.
    fn lexical_cell(&self, callback: NodeId, target: NodeId, value: NodeId) -> Option<SymbolId> {
        let tree = self.tree;
        if !primitive(tree, value) || tree.kind(target) != "Identifier" {
            return None;
        }
        let symbol = self.scopes.symbol_at(tree.span(target).start)?;
        let binding = self.scopes.symbol(symbol);
        let Declaration::Variable(declaration) = binding.declaration else {
            return None;
        };
        let statement = tree.parent(declaration)?;
        (tree.text(statement, "kind") == Some("let")
            && !tree.flag(statement, "declare")
            && !tree.span(callback).contains(binding.span))
        .then_some(symbol)
    }

    /// Only a directly imported framework assertion and its synchronous member chain qualify.
    fn synchronous_assertion_node(&self, node: NodeId) -> bool {
        let tree = self.tree;
        let mut current = node;
        for _ in 0..64 {
            current = tree.inner(current);
            match tree.kind(current) {
                "MemberExpression" => {
                    if !self.synchronous_assertion_member(current) {
                        return false;
                    }
                    let object = tree.child(current, "object").expect("member has an object");
                    current = object;
                }
                "CallExpression" => {
                    let callee = tree.child(current, "callee").expect("call has a callee");
                    current = callee;
                }
                "Identifier" => {
                    return self.synchronous_assertion_import(current);
                }
                _ => return false,
            }
        }
        false
    }

    /// Computed and asynchronous assertion members cannot establish synchronous completion.
    fn synchronous_assertion_member(&self, node: NodeId) -> bool {
        let tree = self.tree;
        !tree.flag(node, "computed")
            && !tree
                .child(node, "property")
                .and_then(|property| tree.text(property, "name"))
                .is_some_and(|name| matches!(name, "resolves" | "rejects"))
    }

    /// The chain base must be a called, named assertion import from the configured framework.
    fn synchronous_assertion_import(&self, node: NodeId) -> bool {
        let tree = self.tree;
        if !tree.outer_parent(node).is_some_and(|call| {
            tree.kind(call) == "CallExpression" && tree.child(call, "callee") == Some(node)
        }) {
            return false;
        }
        let Some(symbol) = self.scopes.symbol_at(tree.span(node).start) else {
            return false;
        };
        let Declaration::Import {
            import,
            ref imported,
            ..
        } = self.scopes.symbol(symbol).declaration
        else {
            return false;
        };
        let crate::lang::Imported::Named(name) = imported else {
            return false;
        };
        self.setting.dialect.assertion(name).is_some()
            && tree
                .child(import, "source")
                .and_then(|source| tree.text(source, "value"))
                .is_some_and(|source| self.setting.dialect.is_api_module(source))
    }

    /// A cell remains at one value after its first hook write, even across queued callbacks.
    fn hook_write_value(&self, symbol: SymbolId) -> Option<String> {
        let mut raw = None;
        for reference in self
            .scopes
            .symbol(symbol)
            .references
            .iter()
            .filter(|reference| reference.write)
        {
            let node = reference.node?;
            let next = self.hook_write_literal(node)?;
            if raw.is_some_and(|prior| prior != next) {
                return None;
            }
            raw = Some(next);
        }
        raw.map(str::to_owned)
    }

    /// Preserve the exact primitive spelling written directly to this reference.
    fn hook_write_literal(&self, node: NodeId) -> Option<&str> {
        let tree = self.tree;
        let assignment = tree.outer_parent(node)?;
        if tree.kind(assignment) != "AssignmentExpression"
            || tree.text(assignment, "operator") != Some("=")
            || tree.inner(tree.child(assignment, "left")?) != node
        {
            return None;
        }
        let value = tree.inner(tree.child(assignment, "right")?);
        if !primitive(tree, value) {
            return None;
        }
        tree.text(value, "raw")
    }

    /// Whether an expression can be evaluated without calling code or reading a property.
    pub fn hook_registration_inert(&self, node: NodeId) -> bool {
        let tree = self.tree;
        let node = tree.inner(node);
        if tree.erased_declaration(node) {
            return true;
        }
        match tree.kind(node) {
            "FunctionDeclaration" | "FunctionExpression" | "ArrowFunctionExpression" => true,
            "Literal" => primitive(tree, node),
            "VariableDeclaration" => tree
                .list(node, "declarations")
                .into_iter()
                .all(|item| item.is_some_and(|item| self.hook_declaration_inert(item))),
            "ObjectExpression" => tree
                .list(node, "properties")
                .into_iter()
                .all(|item| item.is_some_and(|item| self.hook_property_inert(item))),
            "ArrayExpression" => tree
                .list(node, "elements")
                .into_iter()
                .all(|item| item.is_some_and(|item| self.hook_registration_inert(item))),
            "EmptyStatement" => true,
            _ => false,
        }
    }

    /// A registration declaration keeps its identifier-only and inert-initializer requirements.
    fn hook_declaration_inert(&self, node: NodeId) -> bool {
        let tree = self.tree;
        tree.child(node, "id")
            .is_some_and(|id| tree.kind(id) == "Identifier")
            && tree
                .child(node, "init")
                .is_none_or(|init| self.hook_registration_inert(init))
    }

    /// An object entry cannot compute its key or evaluate an effectful value.
    fn hook_property_inert(&self, node: NodeId) -> bool {
        let tree = self.tree;
        tree.kind(node) == "Property"
            && !tree.flag(node, "computed")
            && tree
                .child(node, "value")
                .is_some_and(|value| self.hook_registration_inert(value))
    }
}

/// Primitive values only; see [`crate::lang::primitive`].
pub(crate) fn primitive(tree: &crate::lang::Tree, node: NodeId) -> bool {
    crate::lang::primitive(tree, node)
}
