//! Completed lifecycle effects, protected state and per-owner comparison contexts.

mod placement;

use super::super::{MockUse, ResetEffect};
use super::Candidate;
use crate::lang::NodeId;
use std::collections::HashMap;

struct Effect {
    at: u32,
    scope: Option<NodeId>,
    key: String,
    resets: Vec<ResetEffect>,
}

impl Effect {
    /// Module effects and ancestor effects apply; sibling effects do not.
    fn applies(&self, scopes: &[NodeId]) -> bool {
        self.scope.is_none_or(|scope| scopes.contains(&scope))
    }

    /// Teardown protects the first observation only when it covers every use of that instance.
    fn protects(&self, usage: &MockUse, scopes: &[NodeId], lifetime: &[NodeId]) -> bool {
        self.applies(scopes)
            && self.resets.iter().any(|reset| {
                reset.protects(usage)
                    && (reset.timing != crate::framework::HookTiming::AfterEach
                        || self.applies(lifetime))
            })
    }
}

#[derive(Default)]
pub(super) struct CallerHooks {
    effects: Vec<Effect>,
    owners: HashMap<u32, Vec<NodeId>>,
    scheduling_safe: bool,
    mock_uses: Vec<(u32, MockUse)>,
}

impl CallerHooks {
    /// Publish no scope until every invocation, source and callback has its completed proof.
    pub(super) fn complete(
        mut self,
        batch: &mut Candidate<'_>,
        calls: &[super::Expansion],
        run: &super::Run,
    ) -> Option<Option<HashMap<u32, String>>> {
        if !self.needed(calls) {
            return Some(None);
        }
        if self.owners.is_empty() {
            self = placement::plan(batch, run, true)?;
        }
        if !self.scheduling_complete(calls) {
            return None;
        }
        self.include_calls(batch, calls)?;
        self.charge_contexts(batch)?;
        self.protected_mocks()?;
        self.contexts().map(Some)
    }

    /// General effects need a completed serial schedule; fixed setup retains its prior policy.
    fn scheduling_complete(&self, calls: &[super::Expansion]) -> bool {
        let required = !self.effects.is_empty()
            || calls
                .iter()
                .flat_map(|call| &call.hooks)
                .any(|hook| hook.hook.key.is_none());
        !required || (self.scheduling_safe && calls.iter().all(|call| call.scheduling_safe))
    }

    /// Hook-free callers preserve their existing warm path and do not build unused owner maps.
    fn needed(&self, calls: &[super::Expansion]) -> bool {
        !self.effects.is_empty()
            || !self.mock_uses.is_empty()
            || calls
                .iter()
                .any(|call| !call.hooks.is_empty() || !call.mock_uses.is_empty())
    }

    /// Reserve before copying imported keys or qualifiers into the caller's context plan.
    fn include_calls(
        &mut self,
        batch: &mut Candidate<'_>,
        calls: &[super::Expansion],
    ) -> Option<()> {
        let mut bytes = 0usize;
        for hook in calls.iter().flat_map(|call| &call.hooks) {
            let resets = hook
                .resets
                .len()
                .checked_mul(std::mem::size_of::<ResetEffect>())?;
            bytes = bytes.checked_add(hook.effect.len())?.checked_add(resets)?;
        }
        batch
            .planner
            .charge(bytes.checked_mul(self.owners.len().checked_mul(8)?.max(1))?)?;
        let tree = &batch.module.parsed.tree;
        for call in calls {
            let offset = tree.span(call.call).start;
            let scope = self.owners.get(&offset)?.last().copied();
            self.effects.extend(call.hooks.iter().map(|hook| Effect {
                at: offset,
                scope,
                key: hook.effect.clone(),
                resets: hook.resets.clone(),
            }));
            self.mock_uses
                .extend(call.mock_uses.iter().cloned().map(|usage| (offset, usage)));
        }
        Some(())
    }

    /// Bounds cover scope filtering, escaped serialization and all retained per-site contexts.
    fn charge_contexts(&self, batch: &mut Candidate<'_>) -> Option<()> {
        let bytes = self
            .effects
            .iter()
            .try_fold(0usize, |total, effect| total.checked_add(effect.key.len()))?;
        let depth = self.owners.values().map(Vec::len).max().unwrap_or(0);
        let groups = self
            .effects
            .len()
            .checked_mul(std::mem::size_of::<Vec<&str>>() + std::mem::size_of::<&str>())?;
        let work = bytes
            .checked_mul(6)?
            .checked_add(groups)?
            .checked_add(self.effects.len().checked_mul(depth.max(1))?)?
            .checked_add(batch.module.path.as_os_str().len())?
            .checked_mul(self.owners.len().checked_add(self.mock_uses.len())?)?;
        self.charge_lifetimes(batch, depth)
            .and_then(|()| batch.planner.charge(work))
    }

    /// Reserve map buckets, qualified-key hashing and borrowed-prefix comparisons before use.
    fn charge_lifetimes(&self, batch: &mut Candidate<'_>, depth: usize) -> Option<()> {
        let mut work = self
            .mock_uses
            .len()
            .checked_mul(depth.checked_add(std::mem::size_of::<(&MockUse, &[NodeId])>() * 4)?)?;
        for (_, usage) in &self.mock_uses {
            work = work.checked_add(usage.module.as_os_str().len().checked_mul(4)?)?;
        }
        batch.planner.charge(work)
    }

    /// Equal context strings do not establish the first observation of a mutable mock registry.
    fn protected_mocks(&self) -> Option<()> {
        let lifetimes = self.lifetimes()?;
        for (offset, usage) in &self.mock_uses {
            let scopes = self.owners.get(offset)?;
            let lifetime = lifetimes.get(usage)?;
            if !self
                .effects
                .iter()
                .any(|effect| effect.protects(usage, scopes, lifetime))
            {
                return None;
            }
        }
        Some(())
    }

    /// Borrow common owner prefixes in linear use/depth work, without copying binding identity.
    fn lifetimes(&self) -> Option<HashMap<&MockUse, &[NodeId]>> {
        let mut lifetimes: HashMap<&MockUse, &[NodeId]> = HashMap::new();
        for (offset, usage) in &self.mock_uses {
            let scopes = self.owners.get(offset)?.as_slice();
            lifetimes
                .entry(usage)
                .and_modify(|shared| {
                    let length = shared
                        .iter()
                        .zip(scopes)
                        .take_while(|(a, b)| a == b)
                        .count();
                    let original = *shared;
                    *shared = &original[..length];
                })
                .or_insert(scopes);
        }
        Some(lifetimes)
    }

    /// Nonempty ancestor groups retain topology, phase and registration order without owner IDs.
    fn contexts(mut self) -> Option<HashMap<u32, String>> {
        self.effects.sort_by_key(|effect| effect.at);
        let mut contexts = HashMap::new();
        for (offset, scopes) in self.owners {
            let effects: Vec<Vec<&str>> = std::iter::once(None)
                .chain(scopes.iter().copied().map(Some))
                .map(|scope| {
                    self.effects
                        .iter()
                        .filter(|effect| effect.scope == scope)
                        .map(|effect| effect.key.as_str())
                        .collect::<Vec<_>>()
                })
                .filter(|effects| !effects.is_empty())
                .collect();
            if !effects.is_empty() {
                contexts.insert(offset, serde_json::to_string(&effects).ok()?);
            }
        }
        Some(contexts)
    }
}

/// All reached caller hooks are proved before opening any helper source.
pub(super) fn context(batch: &mut Candidate<'_>, run: &super::Run) -> Option<CallerHooks> {
    placement::plan(batch, run, false)
}
