//! Caller lifecycle facts from the existing lexical-effect and scheduling proofs.

use super::Candidate;
use crate::framework::{HookTiming, Registers};
use crate::inventory::{Site, SiteKind};
use crate::normal::{Normalizer, Structure};

/// Expanded callbacks must preserve the caller's proved synchronous lifecycle.
pub(super) fn scheduling(context: Option<&str>, calls: &[super::Expansion]) -> Option<()> {
    if context.is_some() && calls.iter().any(|call| !call.scheduling_safe) {
        return None;
    }
    Some(())
}

/// Retain a complete module-level lifecycle, or refuse before reading any helper source.
pub(super) fn context(batch: &mut Candidate<'_>, run: &super::Run) -> Option<Option<String>> {
    let hooks: Vec<_> = batch
        .found
        .sites
        .iter()
        .filter_map(|site| match site.kind {
            SiteKind::Registers(Registers::Hook(timing)) => Some((site, timing)),
            _ => None,
        })
        .collect();
    if hooks.is_empty() {
        return Some(None);
    }
    let module = batch.module;
    let parsed = module.parsed;
    let work = parsed
        .tree
        .nodes()
        .count()
        .checked_add(module.source.len())?
        .checked_mul(batch.found.sites.len())?;
    batch.planner.charge(work)?;
    let structure = Structure::of(parsed, batch.found);
    let setting = batch.planner.setting;
    let mut normalizer = Normalizer::new(
        module.path,
        parsed,
        crate::normal::Setting {
            dialect: setting.dialect,
            root: setting.root,
            exports: &run.exports,
            formatting: setting.formatting,
        },
        &structure,
    );
    if !normalizer.hook_scheduling_safe(None) {
        return None;
    }
    let effects = hooks
        .into_iter()
        .map(|(site, timing)| reset(batch, site, timing, &mut normalizer))
        .collect::<Option<Vec<_>>>()?;
    let context = serde_json::to_string(&(&batch.planner.owner, effects)).ok()?;
    Some(Some(context))
}

/// The inventory owns API identity; the position proof owns scope and the normalizer owns effects.
fn reset(
    batch: &Candidate<'_>,
    site: &Site,
    timing: HookTiming,
    normalizer: &mut Normalizer<'_>,
) -> Option<String> {
    if !site.chain.is_empty()
        || !site.labels.is_empty()
        || !batch
            .positions
            .stated
            .get(&site.node)
            .is_some_and(|statement| batch.positions.top_level_statements.contains(statement))
    {
        return None;
    }
    let tree = &batch.module.parsed.tree;
    let arguments = tree.list(site.node, "arguments");
    let [Some(callback)] = arguments.as_slice() else {
        return None;
    };
    let callback = tree.inner(*callback);
    tree.is_function(callback).then_some(())?;
    let effect = super::super::initial_setup(normalizer, callback, timing)?;
    Some(format!("{timing:?}:{effect}"))
}
