//! Bounded root readings over the existing module inventory and reusable import proofs.

use super::{
    module, ImportLimitKind, ImportWork, Inventory, Modules, ProjectImports, Setting,
    MAX_IMPORT_ANALYSIS_PASSES, MAX_IMPORT_SOURCE_BYTES,
};
use crate::lang::Parsed;
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// The borrowed module and settings shared by every pass of one root reading.
///
/// The path identifies the module whose exact source produced `parsed`.
///
/// ```
/// use std::path::Path;
/// use vitest_dedup::{
///     framework::{vitest::DIALECT, Formatting},
///     inventory::{inventory, Input, Modules, Setting},
///     lang::parse,
/// };
///
/// let path = Path::new("example.test.ts");
/// let source = "import { test } from 'vitest'; test('example', () => {});";
/// let parsed = parse(path, source).expect("valid test module");
/// let input = Input::new(path, source, &parsed, Setting {
///     dialect: &DIALECT,
///     globals: false,
///     root: Path::new("."),
///     major: Formatting::Vitest5,
/// });
/// let found = inventory(input, &mut Modules::default());
/// assert_eq!(found.sites.len(), 1);
/// ```
pub struct Input<'a> {
    /// The module's path in the selected source view.
    pub path: &'a Path,
    /// The source that produced the owned syntax.
    pub source: &'a str,
    /// The module's owned syntax and scope facts.
    pub parsed: &'a Parsed,
    /// The dialect, root, globals and formatting for this reading.
    pub setting: Setting<'a>,
}

impl<'a> Input<'a> {
    /// Group one module's existing source, owned syntax and framework settings.
    pub fn new(path: &'a Path, source: &'a str, parsed: &'a Parsed, setting: Setting<'a>) -> Self {
        Self {
            path,
            source,
            parsed,
            setting,
        }
    }

    /// Read one pass through the unchanged module analyzer and fresh lookup state.
    fn analyse(&self, modules: &mut Modules) -> Inventory {
        module::analyse(self, modules, 0, &mut ProjectImports::default()).0
    }
}

/// Retry only when an analysis refusal left reusable proof progress within the existing bounds.
pub(super) fn read(
    input: Input<'_>,
    modules: &mut Modules,
    source_bytes_limit: usize,
) -> Inventory {
    let source_bytes_limit = source_bytes_limit.min(MAX_IMPORT_SOURCE_BYTES);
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
            source_bytes_limit,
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
    /// Whether a link budget refusal prevents further project lookups in this pass.
    pub(super) fn linked_summaries_exhausted(&self) -> bool {
        self.refusal
            .as_ref()
            .is_some_and(|limit| limit.kind == ImportLimitKind::LinkedSummaryBytes)
    }

    /// Release only the temporary proofs and retained-byte accounting when a reading returns.
    fn clear_retained(&mut self) {
        self.source_limit_refusals = HashSet::new();
        self.parsed_imports = HashMap::new();
        self.cycle_exports = HashMap::new();
        self.cycle_bytes = 0;
        self.retained_bytes = 0;
    }
}
