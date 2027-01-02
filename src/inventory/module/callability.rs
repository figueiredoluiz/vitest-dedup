//! Application of registration callee chains.

use super::*;
use crate::framework::{Holder, Presence};

impl<'s> Module<'s> {
    /// Whether chaining `member` builds another registration function rather than registering.
    fn builds(&self, member: &str) -> bool {
        matches!(
            self.setting.dialect.chain_member(member),
            Some(
                Chain::Table(_)
                    | Chain::SkipWhen
                    | Chain::RunWhen
                    | Chain::FixtureExtension
                    | Chain::FixtureScoping
            )
        )
    }

    /// Whether a chain ending in `member` is a value that registers nothing when called.
    fn inert(&self, member: &str) -> bool {
        matches!(
            self.setting.dialect.chain_member(member),
            Some(Chain::FixtureExtension | Chain::FixtureScoping)
        )
    }

    /// What a registration name reached through a namespace registers.
    pub(super) fn api(&self, name: &str) -> Option<Registers> {
        self.setting
            .dialect
            .registration(name)
            .map(|registration| registration.registers)
    }

    /// What applying `steps` to a root of `origin` reads as ([`Applied`]); `None` when a step
    /// leaves the API (a call of a registration function, a namespace member that is not one).
    pub(super) fn apply(&self, origin: Origin, steps: &[Step]) -> Option<Applied> {
        let mut applied = Applied {
            registers: match origin {
                Origin::Api(registers) => Some(registers),
                _ => None,
            },
            pending: false,
            tabled: false,
            start: 0,
        };
        for (index, step) in steps.iter().enumerate() {
            match step {
                Step::Member(name) => self.apply_member(name, index, &mut applied)?,
                Step::Call if applied.pending => applied.pending = false,
                Step::Call => return None,
            }
        }
        Some(applied)
    }

    /// Apply one member to a namespace, test chain, or existing registration value.
    fn apply_member(&self, name: &str, index: usize, applied: &mut Applied) -> Option<()> {
        if applied.registers.is_none() {
            applied.registers = Some(self.api(name)?);
        } else if !applied.pending && !applied.tabled && applied.registers == Some(Registers::Test)
        {
            match self.setting.dialect.test_member(name) {
                Some(member) => {
                    applied.registers = Some(member);
                    applied.start = index + 1;
                }
                None => (applied.pending, applied.tabled) = self.test_chain_builder(name),
            }
        } else {
            applied.pending = self.builds(name);
        }
        Some(())
    }

    /// A test-chain member's builder and table effects before the next call.
    fn test_chain_builder(&self, name: &str) -> (bool, bool) {
        let tabled = matches!(
            self.setting.dialect.chain_member(name),
            Some(Chain::Table(_))
        );
        let pending = self.builds(name);
        (pending, tabled)
    }

    /// Resolve a callee's value and admitted registration from the same application and anchor.
    pub(super) fn resolve(&self, node: NodeId) -> Option<ResolvedCallee<'s>> {
        #[cfg(test)]
        RESOLUTIONS.with(|resolutions| resolutions.set(resolutions.get() + 1));
        let (origin, provenance, steps) = self.chain(node)?;
        if let Some(reach) = origin.reach() {
            return Some(Self::resolve_wrapper(origin, provenance, steps, reach));
        }
        let applied = self.apply(origin, &steps)?;
        let Applied {
            registers, start, ..
        } = applied;
        let member = (start > 0)
            .then(|| self.member_at(node, steps.len() - start))
            .flatten();
        let evaluated = start > 0
            && !member
                .and_then(|member| self.tree.child(member, "object"))
                .is_some_and(|object| self.reads_only(object));
        let value = if evaluated {
            Origin::Wrapper(Reach::Tasks)
        } else {
            registers.map_or(Origin::Namespace, Origin::Api)
        };
        let registration = self.resolved_registration(&applied, &steps, evaluated);
        Some(ResolvedCallee {
            value,
            registration,
            provenance: if evaluated {
                Provenance::Wrapper
            } else {
                provenance
            },
            steps,
            namespace_root: origin == Origin::Namespace,
            start: if evaluated { 0 } else { start },
            member: if evaluated { None } else { member },
        })
    }

    /// The resolved callability of a wrapper and the reach retained by a bare reference.
    fn resolve_wrapper(
        origin: Origin,
        provenance: Provenance,
        steps: Vec<Step<'s>>,
        reach: Reach,
    ) -> ResolvedCallee<'s> {
        // Only a bare wrapper retains its reach; anything derived from it may register tasks.
        let bare = steps.is_empty();
        let reach = if bare { reach } else { Reach::Tasks };
        let derived = matches!(origin, Origin::Derived(_));
        ResolvedCallee {
            value: if derived && bare {
                origin
            } else {
                Origin::Wrapper(reach)
            },
            registration: Some(SiteKind::Wrapper(reach)),
            provenance: if derived && !bare {
                Provenance::Wrapper
            } else {
                provenance
            },
            steps,
            namespace_root: false,
            start: 0,
            member: None,
        }
    }

    /// A completed chain registers only when its final member is callable.
    fn resolved_registration(
        &self,
        applied: &Applied,
        steps: &[Step],
        evaluated: bool,
    ) -> Option<SiteKind> {
        let Applied {
            registers, pending, ..
        } = *applied;
        if pending
            || steps
                .last()
                .is_some_and(|step| matches!(step, Step::Member(name) if self.inert(name)))
        {
            None
        } else {
            registers.map(|registers| {
                if evaluated {
                    SiteKind::Wrapper(Reach::Tasks)
                } else {
                    SiteKind::Registers(registers)
                }
            })
        }
    }

    /// The expression `outer` member or call steps into the callee chain at `node`.
    fn member_at(&self, node: NodeId, outer: usize) -> Option<NodeId> {
        let tree = self.tree;
        let mut node = tree.inner(node);
        for _ in 0..outer {
            node = tree.inner(callee_link(tree, node)?.input);
        }
        Some(node)
    }

    /// Whether evaluating `node` runs no code of the project: a name, or non-computed member reads
    /// of one (`test.skip`).
    pub(super) fn reads_only(&self, node: NodeId) -> bool {
        let tree = self.tree;
        let node = tree.inner(node);
        match tree.kind(node) {
            "Identifier" => true,
            "MemberExpression" if !tree.flag(node, "computed") => tree
                .child(node, "object")
                .is_some_and(|object| self.reads_only(object)),
            _ => false,
        }
    }

    /// The registration function an expression's value is (`test`, `test.skip`,
    /// `test.extend({...})`, `v.describe`), or the namespace.
    pub(super) fn value_origin(&self, node: NodeId) -> Option<Origin> {
        self.resolve(node).map(|callee| callee.value)
    }

    /// A single present modifier of a proved test binding still registers a test when called.
    pub(super) fn terminal_test_member(&self, node: NodeId, resolved: &ResolvedCallee<'s>) -> bool {
        let [Step::Member(member)] = resolved.steps.as_slice() else {
            return false;
        };
        let dialect = self.setting.dialect;
        resolved.registration == Some(SiteKind::Registers(Registers::Test))
            && dialect.chain_member(member).is_some()
            && dialect.presence(Holder::Test, member, self.setting.major) == Presence::Present
            && callee_link(self.tree, node)
                .is_some_and(|link| self.proved_registration_binding(link.input).is_some())
    }

    /// The member expression of a test function `callee` registers through (`test.skip.describe`
    /// for `test.skip.describe.each(rows)`), if it registers through one.
    pub(super) fn registration_member(&self, callee: NodeId) -> Option<NodeId> {
        self.resolve(callee)?.member
    }

    /// The call's registration, including whether it invokes an inline fixture builder.
    pub(super) fn registration(
        &self,
        call: NodeId,
    ) -> Option<(SiteKind, Vec<String>, Provenance, bool)> {
        let link = callee_link(self.tree, call)?;
        if self.stored_test_calls.contains(&call) {
            return Some((
                SiteKind::Registers(Registers::Test),
                Vec::new(),
                Provenance::Direct,
                false,
            ));
        }
        if self.direct_task_calls.contains(&call)
            || (link.kind == CalleeLinkKind::Call && self.literal_fixture(link.input))
        {
            return Some((
                SiteKind::Wrapper(Reach::Tasks),
                Vec::new(),
                Provenance::Wrapper,
                false,
            ));
        }
        if let Some((_, provenance)) = self.pure_sequence_test(call, link.input) {
            return Some((
                SiteKind::Registers(Registers::Test),
                Vec::new(),
                provenance,
                false,
            ));
        }
        let resolved = self.resolve(link.input)?;
        let kind = resolved.registration?;
        let chain = resolved.steps[resolved.start..]
            .iter()
            .map(|step| match step {
                Step::Member(name) => (*name).to_owned(),
                Step::Call => "()".to_owned(),
            })
            .collect();
        let inline_fixture = self.applied_fixture_extension(&resolved);
        Some((kind, chain, resolved.provenance, inline_fixture))
    }

    /// A fixture extension already applied in this resolved callee's chain.
    fn applied_fixture_extension(&self, callee: &ResolvedCallee<'s>) -> bool {
        callee.registration == Some(SiteKind::Registers(Registers::Test))
            && callee.steps.windows(2).any(|steps| {
                matches!(steps, [Step::Member(member), Step::Call]
                    if self.setting.dialect.chain_member(member) == Some(Chain::FixtureExtension))
            })
    }

    /// A literal prefix preserves the proved bare test binding at an immediate call.
    pub(super) fn pure_sequence_test(
        &self,
        call: NodeId,
        callee: NodeId,
    ) -> Option<(NodeId, Provenance)> {
        if self.tree.kind(call) != "CallExpression" || self.tree.flag(call, "optional") {
            return None;
        }
        let node = self.tree.literal_sequence_result(callee)?;
        self.proved_registration_binding(node)?;
        match self.root_origin(node)? {
            (Origin::Api(Registers::Test), provenance) => Some((node, provenance)),
            _ => None,
        }
    }

    /// A call through a fresh literal's own value may register through the selected builder.
    fn literal_fixture(&self, callee: NodeId) -> bool {
        let tree = self.tree;
        let Some(result) = fresh_array_own_slot(tree, callee).or_else(|| {
            let (result, preceding) = fresh_object_own_field(tree, callee)?;
            let preserved = preceding.iter().all(|field| {
                let Field::Node(property) = *field else {
                    return false;
                };
                tree.child(property, "value")
                    .is_some_and(|value| self.builder_prefix_preserves_extension(value))
            });
            preserved.then_some(result)
        }) else {
            return false;
        };
        self.member_call(self.tree.inner(result)).is_some()
            && self
                .resolve(result)
                .is_some_and(|selected| self.fixture_extension_result(result, &selected))
    }
}
