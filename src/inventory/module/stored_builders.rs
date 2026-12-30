//! Stored fixture builders and the calls that evaluate them.

use super::*;

impl<'s> Module<'s> {
    /// Record initialized local calls and report whether an inline export registers on load.
    pub(super) fn collect_stored_sequence_task_calls(
        &mut self,
        builders: &mut HashSet<SymbolId>,
        depth: usize,
    ) -> bool {
        let tree = self.tree;
        let mut registers_on_load = false;
        for declarator in tree.nodes() {
            let Some((symbol, result)) = self.stored_sequence_builder_binding(declarator) else {
                continue;
            };
            let opaque = !self.receivers_tracked();
            if opaque {
                if depth == 0 {
                    // Root reads may still register tests during collection.
                    self.demoted.insert(symbol);
                    continue;
                }
                // A loaded module's builder whose receiver may be replaced is opaque: each call,
                // on load or by an importer, may register tests. Its calls are still scanned, so
                // one made on load is still an eager load.
                self.wrappers.insert(symbol, Reach::Tasks);
            }
            let scopes = &self.parsed.scopes;
            let binding = scopes.symbol(symbol);
            if binding.top_level && !opaque {
                builders.insert(symbol);
            }
            let ordinary = depth == 0 && binding.top_level && self.empty_fixture_argument(result);
            registers_on_load |= self.record_stored_builder_calls(declarator, symbol, ordinary);
        }
        registers_on_load
    }

    /// Record the initialized reads that directly call this builder.
    fn record_stored_builder_calls(
        &mut self,
        declarator: NodeId,
        symbol: SymbolId,
        ordinary: bool,
    ) -> bool {
        let tree = self.tree;
        let inline_export = self.inline_builder_export(declarator);
        let calls = self
            .parsed
            .scopes
            .symbol(symbol)
            .references
            .iter()
            .map(|reference| {
                let read = reference.node?;
                let call = direct_call(tree, read)?;
                crate::lang::proof::initialized(tree, declarator, read)?;
                Some(call)
            });
        if inline_export {
            return calls
                .flatten()
                .any(|call| self.top_level_statement(call).is_some() && !self.unreachable(call));
        }
        if !ordinary {
            self.direct_task_calls.extend(calls.flatten());
            return false;
        }
        let mut closed = true;
        let mut invocations = Vec::new();
        for call in calls {
            closed = closed
                && call.is_some_and(|call| {
                    self.top_level_statement(call).is_some() && self.inline_test_arguments(call)
                });
            invocations.extend(call);
        }
        if closed {
            self.stored_test_calls.extend(invocations);
        } else {
            self.direct_task_calls.extend(invocations);
        }
        false
    }

    /// An extension with no fixture definitions adds no user fixture behavior.
    fn empty_fixture_argument(&self, result: NodeId) -> bool {
        let tree = self.tree;
        let mut arguments = tree.list_entries(result, "arguments");
        let Some(fixtures) = arguments.next().flatten() else {
            return false;
        };
        let fixtures = tree.inner(fixtures);
        arguments.next().is_none()
            && tree.kind(fixtures) == "ObjectExpression"
            && tree.list_entries(fixtures, "properties").next().is_none()
    }

    /// The builder declaration's existing named-export wrapper.
    fn inline_builder_export(&self, declarator: NodeId) -> bool {
        let tree = self.tree;
        tree.parent(declarator)
            .and_then(|declaration| tree.parent(declaration))
            .is_some_and(|parent| tree.kind(parent) == "ExportNamedDeclaration")
    }

    /// Stored fixture builders, and every alias derived from one, stop being registration values
    /// when a framework receiver may have been replaced out of sight: each read of one is an
    /// escape that may register tests this file does not spell. Only a root module demotes, so its
    /// exports, which importers never read, need no demoted form.
    pub(super) fn demote_untracked_builders(&mut self, depth: usize) {
        let builders = self.stored_fixture_builders();
        // An imported module keeps its registrations: they are what it registers on load.
        if depth > 0 || builders.is_empty() || self.receivers_tracked() {
            return;
        }
        for symbol in builders {
            self.origins.remove(&symbol);
            self.registration_bindings.remove(&symbol);
            self.demoted.insert(symbol);
        }
    }

    /// Bindings initialized with a fixture extension of the API (`test.extend({})`), and the
    /// API aliases initialized from one of them. Sequence-selected builders have their own
    /// admission.
    fn stored_fixture_builders(&self) -> HashSet<SymbolId> {
        let tree = self.tree;
        let mut builders = HashSet::new();
        loop {
            let before = builders.len();
            for (_, id, init) in self.initialized_declarators() {
                let Some(symbol) = (tree.kind(id) == "Identifier")
                    .then(|| self.declares(id))
                    .flatten()
                    .filter(|symbol| matches!(self.origins.get(symbol), Some(Origin::Api(_))))
                else {
                    continue;
                };
                if self.derives_fixture_builder(init, &builders) {
                    builders.insert(symbol);
                }
            }
            if builders.len() == before {
                return builders;
            }
        }
    }

    /// Follow the existing fixture chain and each conditional arm once per pass.
    fn derives_fixture_builder(&self, init: NodeId, builders: &HashSet<SymbolId>) -> bool {
        let tree = self.tree;
        let dialect = self.setting.dialect;
        // Either arm of a conditional may be the one bound. A logical value is never an API
        // origin, so it never reaches here.
        let mut pending = vec![tree.inner(init)];
        let mut derived = false;
        while let Some(mut value) = pending.pop() {
            let mut extends = false;
            let root = loop {
                match tree.kind(value) {
                    "CallExpression" => value = tree.inner(self.callee(value)),
                    "MemberExpression" => {
                        extends |= member_name(tree, value).is_some_and(|member| {
                            dialect.chain_member(member) == Some(Chain::FixtureExtension)
                        });
                        let Some(object) = tree.child(value, "object") else {
                            break None;
                        };
                        value = tree.inner(object);
                    }
                    "ConditionalExpression" => {
                        pending.extend(
                            ["consequent", "alternate"]
                                .into_iter()
                                .filter_map(|arm| tree.child(value, arm))
                                .map(|arm| tree.inner(arm)),
                        );
                        break None;
                    }
                    "Identifier" => break self.read(value),
                    _ => break None,
                }
            };
            derived |= extends || root.is_some_and(|root| builders.contains(&root));
        }
        derived
    }

    /// A local const whose sequence initializer selects the framework's fixture builder.
    fn stored_sequence_builder_binding(&self, declarator: NodeId) -> Option<(SymbolId, NodeId)> {
        let tree = self.tree;
        self.stored_builder_declaration(declarator)?;
        let binding = tree.child(declarator, "id")?;
        if tree.kind(binding) != "Identifier" {
            return None;
        }
        let initializer = tree.inner(tree.child(declarator, "init")?);
        let result = tree.final_sequence_result(initializer)?;
        self.member_call(result)?;
        let symbol = self.declares(binding)?;
        if self.reassigned(symbol) {
            return None;
        }
        self.sequence_selects_fixture_builder(initializer, result)
            .then_some((symbol, result))
    }

    /// Require the selected extension and preserve its receiver through every prefix operand.
    fn sequence_selects_fixture_builder(&self, initializer: NodeId, result: NodeId) -> bool {
        let Some(selected) = self.resolve(result) else {
            return false;
        };
        self.fixture_extension_result(result, &selected)
            && self.sequence_prefix_preserves_builder(initializer)
    }

    /// Require a runtime const in an admitted statement container.
    fn stored_builder_declaration(&self, declarator: NodeId) -> Option<()> {
        let tree = self.tree;
        if tree.kind(declarator) != "VariableDeclarator" {
            return None;
        }
        let declaration = tree.parent(declarator)?;
        if tree.text(declaration, "kind") != Some("const") || tree.erased_declaration(declaration) {
            return None;
        }
        let container = tree.parent(declaration)?;
        match tree.kind(container) {
            "Program" | "BlockStatement" | "SwitchCase" => {}
            "ExportNamedDeclaration"
                if !tree.erased_declaration(container)
                    && tree.parent(container) == Some(tree.root()) => {}
            _ => return None,
        }
        Some(())
    }

    /// Every discarded operand evaluated on the way to the selected builder preserves it.
    fn sequence_prefix_preserves_builder(&self, mut sequence: NodeId) -> bool {
        let tree = self.tree;
        while let Some((next, mut prefix)) = tree.sequence_parts(sequence) {
            if !prefix.all(|operand| {
                operand.is_some_and(|operand| self.builder_prefix_preserves_extension(operand))
            }) {
                return false;
            }
            sequence = tree.inner(next);
        }
        true
    }

    /// A primitive read or a plain test declaration with an inline, deferred body.
    pub(super) fn builder_prefix_preserves_extension(&self, operand: NodeId) -> bool {
        let operand = self.tree.inner(operand);
        crate::lang::primitive(self.tree, operand) || self.plain_test_call(operand)
    }
}
