//! Follow admitted project dependencies and retain only their recorded completion results.

use super::{RefusalSnapshot, ResolvedImport};
use crate::inventory::{
    CycleContext, Formatting, ImportLimit, ImportLimitKind, ModuleExports, Modules, Setting,
    MAX_DEPTH, MAX_IMPORT_ANALYSES, MAX_IMPORT_RETAINED_BYTES, MAX_IMPORT_SOURCE_BYTES,
    UNREAD_IMPORTS,
};
use crate::memory::HeapBytes;
use std::path::{Path, PathBuf};

/// The cache identity and counters from immediately before an admitted export analysis.
struct ExportAttempt<'a> {
    import: ResolvedImport<'a>,
    key: (PathBuf, (bool, Formatting)),
    context: Option<CycleContext>,
    cycle_cuts: usize,
    refusals: RefusalSnapshot,
}

impl Modules {
    /// Registering exports, with partial results and the existing refusal when a bound cuts work.
    pub(in crate::inventory) fn exports(
        &mut self,
        path: &Path,
        setting: Setting,
        depth: usize,
    ) -> ModuleExports {
        if self.work.refusal.is_some() {
            return ModuleExports::default();
        }
        let key = setting.key(path);
        if let Some(found) = self.cache.get(&key) {
            return found.clone();
        }
        let context = (!self.work.cycle_exports.is_empty()).then(|| self.cycle_context(path));
        if let Some(found) = context
            .as_ref()
            .and_then(|context| self.work.cycle_exports.get(context))
        {
            self.work.cycle_cuts += 1;
            return found.clone();
        }
        let import = ResolvedImport::new(path, setting, depth);
        if !self.begin_import(import) {
            return ModuleExports::default();
        }
        let attempt = ExportAttempt {
            import,
            key,
            context,
            cycle_cuts: self.work.cycle_cuts,
            refusals: RefusalSnapshot::capture(),
        };
        let result = self.read_exports(import);
        self.active.remove(path);
        let exports = match result {
            Ok(exports) => exports,
            Err(refusal) => {
                if refusal == crate::lang::Refusal::SourceLimit {
                    self.work.source_limit_refusals.insert(attempt.key.0);
                }
                self.record_unread_import();
                return ModuleExports::default();
            }
        };
        self.retain_exports(attempt, &exports);
        exports
    }

    /// Admit and charge one uncached analysis after its cache lookups and before any source read.
    fn begin_import(&mut self, import: ResolvedImport<'_>) -> bool {
        let ResolvedImport { path, depth, .. } = import;
        if depth > MAX_DEPTH {
            self.refuse(ImportLimitKind::Depth, import);
            return false;
        }
        if self.work.source_limit_refusals.contains(path) {
            self.record_unread_import();
            return false;
        }
        if !self.active.insert(path.to_path_buf()) {
            self.work.cycle_cuts += 1;
            return false;
        }
        if self.work.analyses >= MAX_IMPORT_ANALYSES {
            self.active.remove(path);
            self.refuse(ImportLimitKind::Analyses, import);
            return false;
        }
        self.work.analyses += 1;
        true
    }

    /// Read through the existing source authority, checking aggregate bytes before parsing.
    fn read_exports(
        &mut self,
        import: ResolvedImport<'_>,
    ) -> Result<ModuleExports, crate::lang::Refusal> {
        let Some(source) = self.sources.read(import.path) else {
            return Ok(ModuleExports::default());
        };
        if source.len() > MAX_IMPORT_SOURCE_BYTES - self.work.bytes {
            self.refuse(ImportLimitKind::SourceBytes, import);
            return Ok(ModuleExports::default());
        }
        self.work.bytes += source.len();
        self.parsed_exports(import, source)
    }

    /// Retain complete or cycle-scoped summaries only after the original diagnostic/byte checks.
    fn retain_exports(&mut self, attempt: ExportAttempt<'_>, exports: &ModuleExports) {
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
                .saturating_add(std::mem::size_of::<(CycleContext, ModuleExports)>());
            if bytes <= MAX_IMPORT_RETAINED_BYTES - self.work.retained_bytes {
                self.work.cycle_exports.insert(context, exports.clone());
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
    fn cycle_context(&self, path: &Path) -> CycleContext {
        let mut active: Vec<_> = self.active.iter().cloned().collect();
        active.sort_unstable();
        (active, path.to_path_buf())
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
        assert!(modules.exports(&helper, setting, 1).names.is_empty());
        assert!(modules.cache.get(&key).is_none());
        assert_eq!(modules.cache_generation, 0);
        assert!(!modules.work.retry_safe);

        fs::write(config, "{}").unwrap();
        assert!(modules
            .exports(&helper, setting, 1)
            .names
            .contains_key("check"));
        assert!(modules.cache.get(&key).is_some());
    }
}
