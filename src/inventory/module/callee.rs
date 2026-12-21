//! Registration callee roots, chains, and callability proofs.

use super::*;

impl<'s> Module<'s> {
    /// The origin of a chain root, and whether it is a free global.
    pub(super) fn root_origin(&self, node: NodeId) -> Option<(Origin, Provenance)> {
        let tree = self.tree;
        match tree.kind(node) {
            "MemberExpression" if !tree.flag(node, "computed") => {
                let object = tree.child(node, "object")?;
                let property = tree.child(node, "property")?;
                let in_source = self.is_import_meta(object)
                    && self.setting.dialect.in_source_member.is_some()
                    && tree.text(property, "name") == self.setting.dialect.in_source_member;
                in_source.then_some((Origin::Namespace, Provenance::Direct))
            }
            "Identifier" => self.identifier_origin(node),
            _ => None,
        }
    }

    /// The origin attached to a resolved identifier or permitted free name.
    fn identifier_origin(&self, node: NodeId) -> Option<(Origin, Provenance)> {
        let tree = self.tree;
        match self.parsed.scopes.name_at(tree.span(node).start)? {
            Name::Reference(Some(symbol)) if self.wrappers.contains_key(&symbol) => {
                Some((Origin::Wrapper(self.wrappers[&symbol]), Provenance::Wrapper))
            }
            Name::Reference(Some(symbol)) => self.origins.get(&symbol).map(|origin| {
                let provenance = match origin {
                    Origin::Wrapper(_) => Provenance::Wrapper,
                    Origin::Derived(_) => Provenance::Derived,
                    _ => Provenance::Direct,
                };
                (*origin, provenance)
            }),
            Name::Reference(None) if self.setting.globals => self.free_registration_origin(node),
            _ => None,
        }
    }

    /// A configured global registration, opaque when the module rewrites its binding.
    fn free_registration_origin(&self, node: NodeId) -> Option<(Origin, Provenance)> {
        let name = self.tree.text(node, "name")?;
        let registration = self.setting.dialect.registration(name)?;
        Some(if self.global_was_rewritten(name) {
            (Origin::Wrapper(Reach::Tasks), Provenance::Global)
        } else {
            (Origin::Api(registration.registers), Provenance::Global)
        })
    }

    /// A callee chain's root origin and the steps applied to it.
    pub(super) fn chain(&self, node: NodeId) -> Option<(Origin, Provenance, Vec<Step<'s>>)> {
        if !self.scanning.get() {
            return self.walk(node, &mut Vec::new());
        }
        let mut visited = Vec::new();
        let found = self.walk(node, &mut visited);
        if found.is_none() {
            self.dead_chains.borrow_mut().extend(visited);
        }
        found
    }

    /// [`Self::chain`]'s walk, recording each node it passes in `visited`; a node already known to
    /// reach no root ends it.
    fn walk(
        &self,
        mut node: NodeId,
        visited: &mut Vec<NodeId>,
    ) -> Option<(Origin, Provenance, Vec<Step<'s>>)> {
        let tree = self.tree;
        let mut steps = Vec::new();
        let (origin, provenance) = loop {
            node = tree.inner(node);
            if self.dead_chains.borrow().contains(&node) {
                return None;
            }
            if let Some(result) = tree.final_sequence_result(node) {
                // A failed bare sequence rules out a root. A longer chain can fail even
                // when calling the sequence itself registers.
                if steps.is_empty() {
                    visited.push(node);
                }
                let reach = self.sequence_chain_reach(node, result, steps.is_empty())?;
                break (Origin::Wrapper(reach), Provenance::Wrapper);
            }
            visited.push(node);
            if let Some(root) = self.root_origin(node) {
                break root;
            }
            match self.chain_step(node)? {
                ChainStep::Root(origin, provenance) => break (origin, provenance),
                ChainStep::Link(input, step) => {
                    steps.push(step);
                    node = input;
                }
            }
        };
        steps.reverse();
        Some((origin, provenance, steps))
    }

    /// A sequence root either retains the selected wrapper or proves an immediate fixture call.
    fn sequence_chain_reach(&self, node: NodeId, result: NodeId, bare: bool) -> Option<Reach> {
        let selected = self.resolve(result)?;
        match selected.value {
            Origin::Wrapper(reach) => Some(reach),
            _ if bare && self.invokes_sequence_fixture(node, result, &selected) => {
                Some(Reach::Tasks)
            }
            _ => None,
        }
    }

    /// The next link or the root inferred from a joined or opaque call result.
    fn chain_step(&self, node: NodeId) -> Option<ChainStep<'s>> {
        let tree = self.tree;
        let wrapper = ChainStep::Root(Origin::Wrapper(Reach::Tasks), Provenance::Wrapper);
        match tree.kind(node) {
            "ConditionalExpression" => self.conditional_chain_root(node),
            "LogicalExpression" => logical_results(tree, node)
                .any(|operand| self.registration_candidate(operand, self.resolve(operand).as_ref()))
                .then_some(wrapper),
            // What awaiting a registration function resolves to is not read: it may register.
            "AwaitExpression" if self.holds_api(tree.child(node, "argument")?) => Some(wrapper),
            _ => self.link_step(node, wrapper),
        }
    }

    /// Follow a structural callee link, or stop at an opaque call with registering arguments.
    fn link_step(&self, node: NodeId, wrapper: ChainStep<'s>) -> Option<ChainStep<'s>> {
        let link = callee_link(self.tree, node)?;
        let step = match link.kind {
            CalleeLinkKind::Member(name) => Step::Member(name?),
            CalleeLinkKind::Call if self.passes_registration_argument(link.node) => {
                return Some(wrapper)
            }
            CalleeLinkKind::Call | CalleeLinkKind::Tagged => Step::Call,
        };
        Some(ChainStep::Link(link.input, step))
    }

    /// A call handed a registration function may return a registering value.
    fn passes_registration_argument(&self, call: NodeId) -> bool {
        self.tree
            .list(call, "arguments")
            .into_iter()
            .flatten()
            .any(|argument| {
                self.value_origin(argument)
                    .is_some_and(|origin| origin != Origin::Namespace)
            })
    }

    /// Join the existing capabilities of conditional arms, retaining an uncertain registration.
    fn conditional_chain_root(&self, node: NodeId) -> Option<ChainStep<'s>> {
        let arms = [
            self.tree.child(node, "consequent")?,
            self.tree.child(node, "alternate")?,
        ];
        let resolved = arms.map(|arm| self.resolve(arm));
        let origins = resolved
            .each_ref()
            .map(|arm| arm.as_ref().map(|callee| callee.value));
        match (origins[0], origins[1]) {
            (Some(Origin::Api(left)), Some(Origin::Api(right))) if left == right => {
                Some(ChainStep::Root(Origin::Api(left), Provenance::Direct))
            }
            _ if arms
                .into_iter()
                .zip(resolved.each_ref())
                .any(|(arm, resolved)| self.registration_candidate(arm, resolved.as_ref())) =>
            {
                Some(ChainStep::Root(
                    Origin::Wrapper(Reach::Tasks),
                    Provenance::Wrapper,
                ))
            }
            _ => None,
        }
    }

    /// An immediate call of a sequence-selected fixture extension may register tasks.
    fn invokes_sequence_fixture(
        &self,
        sequence: NodeId,
        result: NodeId,
        selected: &ResolvedCallee<'s>,
    ) -> bool {
        let tree = self.tree;
        tree.outer_parent(sequence)
            .and_then(|parent| callee_link(tree, parent))
            .is_some_and(|link| {
                link.kind == CalleeLinkKind::Call && tree.inner(link.input) == sequence
            })
            && self.fixture_extension_result(result, selected)
    }

    /// The resolved value is the result of the framework's own fixture-extension call.
    pub(super) fn fixture_extension_result(
        &self,
        result: NodeId,
        selected: &ResolvedCallee<'s>,
    ) -> bool {
        let api_steps = selected.steps.get(usize::from(selected.namespace_root)..);
        selected.registration == Some(SiteKind::Registers(Registers::Test))
            && matches!(
                api_steps,
                Some([Step::Member(member), Step::Call])
                    if self.setting.dialect.chain_member(member) == Some(Chain::FixtureExtension)
            )
            && self.holds_api_with(result, Some(selected))
    }

    /// A result candidate may register; a coarse API origin alone does not prove callability.
    /// Settle exact origins before admitting mixed results from proved bare aliases.
    pub(super) fn registration_candidate(
        &self,
        node: NodeId,
        resolved: Option<&ResolvedCallee<'s>>,
    ) -> bool {
        match resolved.map(|callee| callee.value) {
            Some(Origin::Wrapper(_) | Origin::Derived(_)) => true,
            Some(Origin::Api(_)) if self.alias_phase != AliasPhase::Exact => {
                matches!(
                    self.proved_registration_binding(node),
                    Some(RegistrationBinding::Alias(Some(_)))
                ) || (self.alias_phase == AliasPhase::Settled
                    && self.holds_api_with(node, resolved))
            }
            _ => false,
        }
    }

    /// The proof that a bare identifier reads a callable registration, after initialization.
    pub(super) fn proved_registration_binding(&self, node: NodeId) -> Option<RegistrationBinding> {
        let node = self.tree.inner(node);
        if self.tree.kind(node) != "Identifier" {
            return None;
        }
        let binding = *self.registration_bindings.get(&self.read(node)?)?;
        match binding {
            RegistrationBinding::FrameworkImport => Some(binding),
            RegistrationBinding::Alias(Some(declarator)) => {
                crate::lang::proof::initialized(self.tree, declarator, node)?;
                Some(binding)
            }
            RegistrationBinding::Alias(None) => None,
        }
    }

    /// Both result arms read the same proved callable, independent of the guard's value.
    pub(super) fn conditional_registration_binding(&self, node: NodeId) -> Option<SymbolId> {
        let tree = self.tree;
        if tree.kind(node) != "ConditionalExpression" {
            return None;
        }
        let consequent = tree.inner(tree.child(node, "consequent")?);
        let alternate = tree.inner(tree.child(node, "alternate")?);
        self.proved_registration_binding(consequent)?;
        self.proved_registration_binding(alternate)?;
        let symbol = self.read(consequent)?;
        (self.read(alternate) == Some(symbol)).then_some(symbol)
    }
}
