//! Conditional AST owners become effective only at proved collection positions.

use super::*;
use crate::framework::{HookTiming, Registers};
use crate::inventory::{Site, SiteKind};
use crate::normal::{Normalizer, Structure};
use std::collections::HashSet;

struct Collector<'a, 'source> {
    batch: &'a Candidate<'source>,
    structure: &'a Structure,
    normalizer: Normalizer<'a>,
    facts: CallerHooks,
    callbacks: HashSet<NodeId>,
    scheduled: Vec<NodeId>,
}

impl<'a, 'source> Collector<'a, 'source> {
    /// The normalizer and owner proof read the same complete, recorded inventory.
    fn new(
        batch: &'a Candidate<'source>,
        structure: &'a Structure,
        run: &'a super::super::Run,
    ) -> Self {
        let module = batch.module;
        let setting = batch.planner.setting;
        let normalizer = Normalizer::new(
            module.path,
            module.parsed,
            crate::normal::Setting {
                dialect: setting.dialect,
                root: setting.root,
                exports: &run.exports,
                formatting: setting.formatting,
            },
            structure,
        );
        Self {
            batch,
            structure,
            normalizer,
            facts: CallerHooks::default(),
            callbacks: HashSet::new(),
            scheduled: Vec::new(),
        }
    }

    /// A scope is authorized by the position proof and the shared callback ancestry fact.
    fn owner(&mut self, node: NodeId) -> Option<Option<NodeId>> {
        let tree = &self.batch.module.parsed.tree;
        let owner = tree.collection_owner(node, None, |callback| {
            self.structure.suites.contains_key(&callback)
        })?;
        let scope = owner.callbacks.last().copied();
        self.facts
            .owners
            .insert(tree.span(node).start, owner.callbacks);
        Some(scope)
    }

    /// Deferred templates obtain activation and ownership from their completed invocations.
    fn site(&mut self, site: &Site) -> Option<()> {
        let batch = self.batch;
        if !batch.positions.stated.contains_key(&site.node)
            && !batch.positions.result_sites.contains(&site.node)
        {
            return Some(());
        }
        let scope = self.owner(site.node)?;
        match site.kind {
            SiteKind::Registers(Registers::Hook(timing)) => self.hook(site, timing, scope)?,
            SiteKind::Registers(Registers::Test) => self.test_uses(site),
            _ => {}
        }
        if matches!(
            site.kind,
            SiteKind::Registers(Registers::Test | Registers::Hook(_))
        ) {
            self.scheduled.push(site.node);
        }
        Some(())
    }

    /// API identity comes from inventory; completion, phase and cells come from the normal proof.
    fn hook(&mut self, site: &Site, timing: HookTiming, scope: Option<NodeId>) -> Option<()> {
        if !site.chain.is_empty() {
            return None;
        }
        let module = self.batch.module;
        let tree = &module.parsed.tree;
        let arguments = tree.list(site.node, "arguments");
        let [Some(callback)] = arguments.as_slice() else {
            return None;
        };
        let callback = tree.inner(*callback);
        tree.is_function(callback).then_some(())?;
        let effect = self
            .normalizer
            .lifecycle_effects(callback, timing, &self.batch.mocks)?;
        let key = effect.identity(timing, module.path)?;
        let resets = ResetEffect::qualify(module.path, effect.resets);
        self.facts.effects.push(Effect {
            at: tree.span(site.node).start,
            scope,
            key,
            resets,
        });
        self.callbacks.insert(callback);
        Some(())
    }

    /// Only a reached test's own mock observations require its effective lifecycle boundary.
    fn test_uses(&mut self, site: &Site) {
        let module = self.batch.module;
        let tree = &module.parsed.tree;
        self.facts.mock_uses.extend(
            self.batch
                .mocks
                .persistent_uses
                .iter()
                .filter(|(node, _)| tree.span(site.node).contains(tree.span(**node)))
                .map(|(_, &symbol)| {
                    (
                        tree.span(site.node).start,
                        MockUse {
                            module: module.path.to_path_buf(),
                            symbol,
                        },
                    )
                }),
        );
    }

    /// Completed hook callbacks discharge only their own deferred boundary.
    fn finish(mut self) -> Option<CallerHooks> {
        self.facts.scheduling_safe = self.normalizer.lifecycle_scheduling_safe(
            &self.scheduled,
            &self.callbacks,
            &self.batch.mocks,
        );
        if !self.facts.effects.is_empty() && !self.facts.scheduling_safe {
            return None;
        }
        Some(self.facts)
    }
}

/// Pure callers retain their original warm path until an actual lifecycle needs placement.
pub(super) fn plan(
    batch: &mut Candidate<'_>,
    run: &super::super::Run,
    force: bool,
) -> Option<CallerHooks> {
    if !force && !needed(batch) {
        return Some(CallerHooks::default());
    }
    let module = batch.module;
    batch.planner.charge(
        module
            .parsed
            .tree
            .nodes()
            .count()
            .checked_add(module.source.len())?
            .checked_mul(batch.found.sites.len())?,
    )?;
    let structure = Structure::of(module.parsed, batch.found);
    let mut collector = Collector::new(batch, &structure, run);
    for site in &batch.found.sites {
        collector.site(site)?;
    }
    for &node in &batch.positions.result_sites {
        collector.owner(node)?;
    }
    collector.finish()
}

/// Avoid building owner facts for a pure caller until imported lifecycle requires them.
fn needed(batch: &Candidate<'_>) -> bool {
    let reached_hook = batch.found.sites.iter().any(|site| {
        matches!(site.kind, SiteKind::Registers(Registers::Hook(_)))
            && batch.positions.stated.contains_key(&site.node)
    });
    !batch.mocks.persistent_uses.is_empty() || reached_hook
}
