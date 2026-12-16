//! Bounded root readings over the existing module inventory and reusable import proofs.

use super::{
    module, ImportLimitKind, ImportWork, Inventory, Modules, ProjectImports, Setting,
    MAX_IMPORT_ANALYSIS_PASSES,
};
use crate::lang::Parsed;
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// The borrowed module and settings shared by every pass of one root reading.
pub(super) struct Input<'a> {
    /// The module's path in the selected source view.
    pub(super) path: &'a Path,
    /// The source that produced the owned syntax.
    pub(super) source: &'a str,
    /// The module's owned syntax and scope facts.
    pub(super) parsed: &'a Parsed,
    /// The dialect, root, globals and formatting for this reading.
    pub(super) setting: Setting<'a>,
}

impl Input<'_> {
    /// Read one pass through the unchanged module analyzer and fresh lookup state.
    fn analyse(&self, modules: &mut Modules) -> Inventory {
        module::analyse(
            self.path,
            self.source,
            self.parsed,
            self.setting,
            modules,
            0,
            &mut ProjectImports::default(),
        )
        .0
    }
}

/// Retry only when an analysis refusal left reusable proof progress within the existing bounds.
pub(super) fn read(input: Input<'_>, modules: &mut Modules) -> Inventory {
    let mut prior_analyses = 0usize;
    let mut bytes = 0usize;
    let mut cycle_exports = HashMap::new();
    let mut cycle_bytes = 0;
    for pass in 1..=MAX_IMPORT_ANALYSIS_PASSES {
        let cache_generation = modules.cache_generation;
        let cycle_entries = cycle_exports.len();
        modules.work = ImportWork {
            prior_analyses,
            bytes,
            cycle_exports,
            cycle_bytes,
            retained_bytes: cycle_bytes,
            ..ImportWork::default()
        };
        let found = input.analyse(modules);
        let analysis_refusal = matches!(
            modules.work.refusal.as_ref().map(|limit| limit.kind),
            Some(ImportLimitKind::Analyses)
        );
        let cache_progress = modules.cache_generation > cache_generation
            || modules.work.cycle_exports.len() > cycle_entries;
        if !analysis_refusal
            || !cache_progress
            || !modules.work.retry_safe
            || pass == MAX_IMPORT_ANALYSIS_PASSES
        {
            modules.work.clear_retained();
            return found;
        }
        prior_analyses = prior_analyses.saturating_add(modules.work.analyses);
        bytes = modules.work.bytes;
        cycle_exports = std::mem::take(&mut modules.work.cycle_exports);
        cycle_bytes = modules.work.cycle_bytes;
    }
    unreachable!("the bounded import retry loop always returns")
}

impl ImportWork {
    /// Release only the temporary proofs and retained-byte accounting when a reading returns.
    fn clear_retained(&mut self) {
        self.source_limit_refusals = HashSet::new();
        self.parsed_imports = HashMap::new();
        self.cycle_exports = HashMap::new();
        self.cycle_bytes = 0;
        self.retained_bytes = 0;
    }
}
