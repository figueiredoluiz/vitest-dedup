//! Completion and ordered effects, independent of the hook-deletion proof.

use super::*;
use crate::framework::HookTiming;
use crate::framework::MockReset;
use crate::inventory::lifecycle::MockEffects;

/// Ordered context and the independent phase/target facts needed by state consumers.
pub(crate) struct LifecycleEffects {
    pub key: String,
    pub resets: Vec<(HookTiming, MockReset, Option<SymbolId>)>,
}

impl LifecycleEffects {
    /// Structured identity preserves phase, source and effects without delimiter ambiguity.
    pub(crate) fn identity(&self, timing: HookTiming, path: &std::path::Path) -> Option<String> {
        serde_json::to_string(&(format!("{timing:?}"), path, &self.key)).ok()
    }
}

struct Effects<'a, 'source> {
    normalizer: &'a Normalizer<'source>,
    callback: NodeId,
    timing: HookTiming,
    mocks: &'a MockEffects,
    continuation: Option<NodeId>,
    phase: HookTiming,
    keys: Vec<String>,
    resets: Vec<(HookTiming, MockReset, Option<SymbolId>)>,
    writes: Vec<(HookTiming, NodeId)>,
}

impl Effects<'_, '_> {
    /// A single ordered body lowers explicit and implicit returned cleanup through the same path.
    fn statement(&mut self, statement: NodeId, last: bool) -> Option<()> {
        if self.continuation == Some(statement) {
            self.phase = ending(self.timing)?;
            self.keys.push("run".to_owned());
            return Some(());
        }
        let tree = self.normalizer.tree;
        if let Some(cleanup) = self.returned(statement) {
            return self.cleanup(cleanup, last);
        }
        let expression = if tree.kind(statement) == "ExpressionStatement" {
            tree.child(statement, "expression")?
        } else {
            statement
        };
        let expression = tree.inner(expression);
        let (key, write) =
            self.normalizer
                .lifecycle_expression(self.callback, expression, self.mocks)?;
        self.keys.push(key);
        if let Some(write) = write {
            self.writes.push((self.phase, write));
        }
        if let Some(&(reset, target)) = self.mocks.resets.get(&expression) {
            self.resets.push((self.phase, reset, target));
        }
        Some(())
    }

    /// Only the callback's direct return can register deferred cleanup.
    fn returned(&self, statement: NodeId) -> Option<NodeId> {
        let tree = self.normalizer.tree;
        if tree.kind(statement) == "ReturnStatement" {
            return Some(tree.inner(tree.child(statement, "argument")?));
        }
        tree.child(self.callback, "body")
            .map(|body| tree.inner(body))
            .filter(|&body| {
                body == statement
                    && (tree.is_function(statement)
                        || (matches!(self.timing, HookTiming::BeforeEach | HookTiming::BeforeAll)
                            && self.mocks.reset_returns_callable(statement)))
            })
    }

    /// Cleanup is deferred to the corresponding end boundary, never run during registration.
    fn cleanup(&mut self, callback: NodeId, last: bool) -> Option<()> {
        if !last
            || !matches!(self.timing, HookTiming::BeforeEach | HookTiming::BeforeAll)
            || !self.normalizer.tree.is_function(callback)
        {
            return None;
        }
        let cleanup =
            self.normalizer
                .lifecycle_effects(callback, ending(self.timing)?, self.mocks)?;
        self.keys.push(format!("cleanup:{}", cleanup.key));
        self.resets.extend(cleanup.resets);
        Some(())
    }

    /// A suffix cannot borrow the old around reader's assumption that every write is a prefix.
    fn stable_suffix(&self) -> bool {
        if self.timing != HookTiming::AroundEach {
            return true;
        }
        let symbol = |node| {
            self.normalizer
                .scopes
                .symbol_at(self.normalizer.tree.span(node).start)
        };
        let prefix: HashSet<_> = self
            .writes
            .iter()
            .filter(|(phase, _)| *phase == HookTiming::BeforeEach)
            .filter_map(|(_, node)| symbol(*node))
            .collect();
        self.writes
            .iter()
            .filter(|(phase, _)| *phase == HookTiming::AfterEach)
            .all(|(_, node)| {
                symbol(*node).is_some_and(|symbol| prefix.contains(&symbol))
                    || (self.normalizer.restores_initializer(*node)
                        && self.normalizer.starts_from_initializer(*node))
            })
    }
}

/// The framework phase determines which end boundary executes a continuation or cleanup suffix.
fn ending(timing: HookTiming) -> Option<HookTiming> {
    match timing {
        HookTiming::BeforeEach | HookTiming::AroundEach => Some(HookTiming::AfterEach),
        HookTiming::BeforeAll | HookTiming::AroundAll => Some(HookTiming::AfterAll),
        _ => None,
    }
}

impl Normalizer<'_> {
    /// A finite effect sequence; retaining it does not establish idempotence or initial state.
    pub(crate) fn lifecycle_effects(
        &self,
        callback: NodeId,
        timing: HookTiming,
        mocks: &MockEffects,
    ) -> Option<LifecycleEffects> {
        if self.structure.direct_eval {
            return None;
        }
        let tree = self.tree;
        let (body, continuation) = self.lifecycle_body(callback, timing)?;
        let statements = self.lifecycle_statements(tree.inner(body))?;
        let phase = match timing {
            HookTiming::AroundEach => HookTiming::BeforeEach,
            HookTiming::AroundAll => HookTiming::BeforeAll,
            _ => timing,
        };
        let mut effects = Effects {
            normalizer: self,
            callback,
            timing,
            mocks,
            continuation,
            phase,
            keys: Vec::new(),
            resets: Vec::new(),
            writes: Vec::new(),
        };
        for (index, statement) in statements.iter().copied().enumerate() {
            effects.statement(statement, index + 1 == statements.len())?;
        }
        effects.stable_suffix().then_some(())?;
        Some(LifecycleEffects {
            key: serde_json::to_string(&effects.keys).ok()?,
            resets: effects.resets,
        })
    }

    /// An around boundary has a canonical continuation; ordinary hooks are synchronous.
    fn lifecycle_body(
        &self,
        callback: NodeId,
        timing: HookTiming,
    ) -> Option<(NodeId, Option<NodeId>)> {
        if matches!(timing, HookTiming::AroundEach | HookTiming::AroundAll) {
            Some((
                self.tree.child(callback, "body")?,
                Some(self.continuation(callback)?),
            ))
        } else {
            Some((
                self.tree.synchronous_body_without_parameters(callback)?,
                None,
            ))
        }
    }

    /// A canonical continuation is used once, directly and unconditionally, with no arguments.
    fn continuation(&self, callback: NodeId) -> Option<NodeId> {
        let read = self.continuation_read(callback)?;
        let call = self.continuation_call(read)?;
        let tree = self.tree;
        let awaited = tree.outer_parent(call)?;
        (tree.kind(awaited) == "AwaitExpression").then_some(())?;
        let statement = tree.parent(awaited)?;
        (tree.kind(statement) == "ExpressionStatement"
            && tree.parent(statement) == tree.child(callback, "body"))
        .then_some(statement)
    }

    /// Only a single unwritten reference can designate the continuation.
    fn continuation_read(&self, callback: NodeId) -> Option<NodeId> {
        let tree = self.tree;
        if !tree.flag(callback, "async") || tree.flag(callback, "generator") {
            return None;
        }
        let parameters = tree.list(callback, "params");
        let [Some(parameter)] = parameters.as_slice() else {
            return None;
        };
        (tree.kind(*parameter) == "Identifier").then_some(())?;
        let symbol = self.scopes.symbol_at(tree.span(*parameter).start)?;
        let references = &self.scopes.symbol(symbol).references;
        let [reference] = references.as_slice() else {
            return None;
        };
        crate::lang::proof::unwritten(self.scopes, symbol)?;
        reference.node
    }

    /// The unique reference is called directly, without optional evaluation or arguments.
    fn continuation_call(&self, read: NodeId) -> Option<NodeId> {
        let tree = self.tree;
        let call = tree.outer_parent(read)?;
        (tree.kind(call) == "CallExpression"
            && tree.child(call, "callee").map(|node| tree.inner(node)) == Some(read)
            && !tree.flag(call, "optional")
            && tree.list(call, "arguments").is_empty())
        .then_some(call)
    }

    /// A block and an expression-bodied callback share the same ordered effect lowering.
    fn lifecycle_statements(&self, body: NodeId) -> Option<Vec<NodeId>> {
        if self.tree.kind(body) == "BlockStatement" {
            self.tree.list(body, "body").into_iter().collect()
        } else {
            Some(vec![body])
        }
    }

    /// Only primitive lexical overwrites and recorded intrinsic resets have known completion.
    fn lifecycle_expression(
        &self,
        callback: NodeId,
        expression: NodeId,
        mocks: &MockEffects,
    ) -> Option<(String, Option<NodeId>)> {
        if let Some(reset) = mocks.resets.get(&expression) {
            return Some((format!("mock:{reset:?}"), None));
        }
        let tree = self.tree;
        if tree.kind(expression) != "AssignmentExpression"
            || tree.text(expression, "operator") != Some("=")
        {
            return None;
        }
        let target = tree.inner(tree.child(expression, "left")?);
        let value = tree.inner(tree.child(expression, "right")?);
        let symbol = self.lexical_cell(callback, target, value)?;
        Some((
            format!("write:{symbol:?}:{}", tree.text(value, "raw")?),
            Some(target),
        ))
    }

    /// Proved hook bodies may contain their canonical boundary; tests still prove synchrony.
    pub(crate) fn lifecycle_scheduling_safe(
        &self,
        sites: &[NodeId],
        hooks: &HashSet<NodeId>,
        mocks: &MockEffects,
    ) -> bool {
        let tree = self.tree;
        let scheduled: Vec<_> = sites.iter().map(|&node| tree.span(node)).collect();
        let runtime: HashSet<_> = self.structure.run_time.iter().copied().collect();
        tree.nodes()
            .filter(|&node| {
                tree.is_function(node)
                    && runtime.contains(&tree.span(node))
                    && scheduled.iter().any(|site| site.contains(tree.span(node)))
            })
            .all(|callback| {
                hooks.contains(&callback)
                    || std::iter::once(callback)
                        .chain(tree.descendants(callback))
                        .all(|node| self.lifecycle_node_synchronous(node, &runtime, mocks))
            })
    }

    /// Scheduling reads recorded intrinsic facts and retains unknown call/member uncertainty.
    fn lifecycle_node_synchronous(
        &self,
        node: NodeId,
        runtime: &HashSet<Span>,
        mocks: &MockEffects,
    ) -> bool {
        let tree = self.tree;
        if mocks.synchronous.contains(&node) {
            return true;
        }
        match tree.kind(node) {
            "AwaitExpression"
            | "YieldExpression"
            | "ImportExpression"
            | "NewExpression"
            | "TaggedTemplateExpression"
            | "SpreadElement"
            | "ClassBody" => false,
            "CallExpression" | "MemberExpression" => self.synchronous_assertion_node(node),
            _ if tree.is_function(node) => {
                !tree.flag(node, "async")
                    && !tree.flag(node, "generator")
                    && runtime.contains(&tree.span(node))
            }
            "Property" => {
                tree.text(node, "kind").is_none_or(|kind| kind == "init")
                    && !tree.flag(node, "computed")
            }
            _ => true,
        }
    }
}
