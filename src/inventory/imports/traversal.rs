//! Follow admitted project dependencies and retain only their recorded completion results.

use super::{ExportAnalysis, RefusalSnapshot, ResolvedImport};
use crate::inventory::{
    CycleContext, CyclicExports, Formatting, ImportLimit, ImportLimitKind, ImportWork,
    ModuleExports, Modules, ProjectImports, Setting, SourceLimitEdge, MAX_DEPTH,
    MAX_IMPORT_ANALYSES, MAX_IMPORT_RETAINED_BYTES, MAX_LINKED_SUMMARY_BYTES, UNREAD_IMPORTS,
};
use crate::memory::HeapBytes;
use std::collections::HashSet;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

/// The cache identity and counters from immediately before an admitted export analysis.
struct ExportAttempt<'a> {
    import: ResolvedImport<'a>,
    key: (PathBuf, (bool, Formatting)),
    context: Option<CycleContext>,
    cycle_cuts: usize,
    refusals: RefusalSnapshot,
}

/// The first gate that stopped an uncached import.
enum ImportStop {
    ActiveCycle,
    Refused,
}

impl ProjectImports {
    /// Remember the resolution and any source-limit cut on a sole project lookup.
    pub(super) fn record_resolution(
        &mut self,
        resolved: Option<PathBuf>,
        specifier: &str,
        work: &ImportWork,
    ) {
        self.sole_source_limit = if self.seen {
            None
        } else {
            resolved
                .as_ref()
                .filter(|path| work.source_limit_refusals.contains(*path))
                .map(|dependency| SourceLimitEdge {
                    specifier: specifier.to_owned(),
                    dependency: dependency.clone(),
                })
        };
        self.last_resolved = resolved;
        self.seen = true;
    }
}

impl CycleContext {
    /// Encode only direct cuts to external ancestors in this exact scope.
    fn required_ancestors(&self, edges: &HashSet<PathBuf>) -> Option<NonZeroUsize> {
        let mut mask = 0;
        for path in edges {
            let index = self.ancestors.binary_search(path).ok()?;
            mask |= 1_usize.checked_shl(index as u32)?;
        }
        NonZeroUsize::new(mask)
    }
}

impl HeapBytes for CycleContext {
    /// Charge the fixed ancestor array and the paths it owns.
    fn heap_bytes(&self) -> usize {
        std::mem::size_of_val(self.ancestors.as_ref())
            .saturating_add(self.ancestors.iter().map(HeapBytes::heap_bytes).sum())
            .saturating_add(self.module.heap_bytes())
    }
}

impl CyclicExports {
    /// Check a recorded membership proof after the caller has matched the exact cache scope.
    pub(in crate::inventory) fn direct_cuts_match(
        &self,
        context: &CycleContext,
        active: &HashSet<PathBuf>,
    ) -> Option<bool> {
        self.required_ancestors.map(|mask| {
            context
                .ancestors
                .iter()
                .take(usize::BITS as usize)
                .enumerate()
                .filter(|(index, _)| mask.get() & (1_usize << index) != 0)
                .all(|(_, path)| active.contains(path))
        })
    }
}

impl Modules {
    /// Charge a resolved link against the allowance shared by active analysis frames.
    pub(in crate::inventory) fn reserve_linked_summary(
        &mut self,
        import: ResolvedImport<'_>,
        bytes: usize,
    ) -> bool {
        if bytes > MAX_LINKED_SUMMARY_BYTES - self.work.linked_summary_bytes {
            self.refuse(ImportLimitKind::LinkedSummaryBytes, import);
            return false;
        }
        self.work.linked_summary_bytes += bytes;
        true
    }

    /// Registering exports, or a direct active-cycle cut before this request read any source.
    pub(in crate::inventory) fn exports(
        &mut self,
        path: &Path,
        setting: Setting,
        depth: usize,
    ) -> Option<ModuleExports> {
        if self.work.refusal.is_some() {
            return Some(ModuleExports::default());
        }
        let key = setting.key(path);
        if let Some(found) = self.cache.get(&key) {
            return Some(found.clone());
        }
        let context = (!self.work.cycle_exports.is_empty()).then(|| self.cycle_context(path));
        if let Some(found) = context.as_ref().and_then(|context| {
            self.work.cycle_exports.get(context).filter(|found| {
                found
                    .direct_cuts_match(context, &self.active)
                    .unwrap_or(true)
            })
        }) {
            self.work.cycle_cuts += 1;
            return Some(found.exports.clone());
        }
        let import = ResolvedImport::new(path, setting, depth);
        match self.begin_import(import) {
            Ok(()) => {}
            Err(ImportStop::ActiveCycle) => return None,
            Err(ImportStop::Refused) => return Some(ModuleExports::default()),
        }
        let attempt = ExportAttempt {
            import,
            key,
            context,
            cycle_cuts: self.work.cycle_cuts,
            refusals: RefusalSnapshot::capture(),
        };
        Some(self.finish_exports(attempt))
    }

    /// Release the active path and retain the outcome only after a completed import.
    fn finish_exports(&mut self, attempt: ExportAttempt<'_>) -> ModuleExports {
        let result = self.read_exports(attempt.import);
        self.active.remove(attempt.import.path);
        let analysis = match result {
            Ok(analysis) => analysis,
            Err(refusal) => {
                if refusal == crate::lang::Refusal::SourceLimit {
                    self.work.source_limit_refusals.insert(attempt.key.0);
                }
                self.record_unread_import();
                return ModuleExports::default();
            }
        };
        self.retain_exports(attempt, &analysis);
        analysis.exports
    }

    /// Admit and charge one uncached analysis after its cache lookups and before any source read.
    fn begin_import(&mut self, import: ResolvedImport<'_>) -> Result<(), ImportStop> {
        let ResolvedImport { path, depth, .. } = import;
        if depth > MAX_DEPTH {
            self.refuse(ImportLimitKind::Depth, import);
            return Err(ImportStop::Refused);
        }
        if self.work.source_limit_refusals.contains(path) {
            self.record_unread_import();
            return Err(ImportStop::Refused);
        }
        if !self.active.insert(path.to_path_buf()) {
            self.work.cycle_cuts += 1;
            return Err(ImportStop::ActiveCycle);
        }
        if self.work.analyses >= MAX_IMPORT_ANALYSES {
            self.active.remove(path);
            self.refuse(ImportLimitKind::Analyses, import);
            return Err(ImportStop::Refused);
        }
        self.work.analyses += 1;
        Ok(())
    }

    /// Read through the existing source authority, checking aggregate bytes before parsing.
    fn read_exports(
        &mut self,
        import: ResolvedImport<'_>,
    ) -> Result<ExportAnalysis, crate::lang::Refusal> {
        let Some(source) = self.sources.read(import.path) else {
            return Ok(ExportAnalysis::default());
        };
        if source.len() > self.work.source_bytes_limit - self.work.bytes {
            self.refuse(ImportLimitKind::SourceBytes, import);
            return Ok(ExportAnalysis::default());
        }
        self.work.bytes += source.len();
        self.parsed_exports(import, source)
    }

    /// Retain complete or cycle-scoped summaries only after the original diagnostic/byte checks.
    fn retain_exports(&mut self, attempt: ExportAttempt<'_>, analysis: &ExportAnalysis) {
        let exports = &analysis.exports;
        let reusable = attempt.refusals.unchanged();
        if !reusable {
            self.work.retry_safe = false;
        }
        if self.work.refusal.is_some() || !reusable {
            return;
        }
        if self.work.cycle_cuts == attempt.cycle_cuts {
            if self.cache.insert(attempt.key, exports.clone()).is_none() {
                self.cache_generation = self.cache_generation.saturating_add(1);
            }
        } else {
            let context = attempt
                .context
                .unwrap_or_else(|| self.cycle_context(attempt.import.path));
            let bytes = context
                .heap_bytes()
                .saturating_add(exports.heap_bytes())
                .saturating_add(std::mem::size_of::<(CycleContext, CyclicExports)>());
            if bytes <= MAX_IMPORT_RETAINED_BYTES - self.work.retained_bytes {
                let required_ancestors = analysis
                    .direct_cycle_edges
                    .as_ref()
                    .and_then(|edges| context.required_ancestors(edges));
                let summary = CyclicExports {
                    exports: exports.clone(),
                    required_ancestors,
                };
                self.work.cycle_exports.insert(context, summary);
                self.work.cycle_bytes += bytes;
                self.work.retained_bytes += bytes;
            }
        }
    }

    /// Record only the first refusal, using the admitted import and current aggregate work.
    fn refuse(&mut self, kind: ImportLimitKind, import: ResolvedImport<'_>) {
        let ResolvedImport {
            path,
            setting,
            depth,
        } = import;
        if self.work.refusal.is_none() {
            self.work.refusal = Some(ImportLimit {
                kind,
                module: self
                    .sources
                    .relative(path, setting.root)
                    .or_else(|| path.strip_prefix(setting.root).ok().map(Path::to_path_buf))
                    .or_else(|| path.file_name().map(PathBuf::from))
                    .unwrap_or_else(|| PathBuf::from("<module>")),
                depth,
                analyses: self.work.prior_analyses.saturating_add(self.work.analyses),
                bytes: self.work.bytes,
            });
        }
    }

    /// The current active ancestors, in a stable order, and the requested module.
    pub(in crate::inventory) fn cycle_context(&self, path: &Path) -> CycleContext {
        let mut active: Vec<_> = self.active.iter().cloned().collect();
        active.sort_unstable();
        CycleContext {
            ancestors: active.into_boxed_slice(),
            module: path.to_path_buf(),
        }
    }

    /// Preserve the diagnostic and retry restriction for a fresh or replayed parser refusal.
    pub(super) fn record_unread_import(&mut self) {
        self.work.retry_safe = false;
        UNREAD_IMPORTS.with(|count| count.set(count.get() + 1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A nested config refusal cannot become a reusable export summary or retry progress.
    #[test]
    fn config_traversal_refuses_incomplete_export_cache_entries() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let helper = root.join("helper.ts");
        fs::write(&helper, "export { test as check } from './runner';").unwrap();
        fs::write(root.join("runner.ts"), "export { test } from 'vitest';").unwrap();
        // The root config plus 32 bases exceeds the 32-read traversal allowance.
        let bases: Vec<_> = (0..32)
            .map(|index| {
                let name = format!("./base-{index}.json");
                fs::write(root.join(&name), "{}").unwrap();
                name
            })
            .collect();
        let config = root.join("tsconfig.json");
        fs::write(&config, serde_json::json!({ "extends": bases }).to_string()).unwrap();
        let setting = Setting {
            dialect: &crate::framework::vitest::DIALECT,
            globals: false,
            root,
            major: Formatting::Unknown,
        };
        let mut modules = Modules::default();
        let key = setting.key(&helper);
        assert!(modules
            .exports(&helper, setting, 1)
            .unwrap()
            .names
            .is_empty());
        assert!(modules.cache.get(&key).is_none());
        assert_eq!(modules.cache_generation, 0);
        assert!(!modules.work.retry_safe);

        fs::write(config, "{}").unwrap();
        assert!(modules
            .exports(&helper, setting, 1)
            .unwrap()
            .names
            .contains_key("check"));
        assert!(modules.cache.get(&key).is_some());
    }
}
