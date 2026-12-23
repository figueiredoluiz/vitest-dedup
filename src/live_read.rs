//! Current-tree extraction bookkeeping over recorded discovery and engine facts.
use crate::diagnostics::{self, Sanitized};
use crate::read_pass::{HelperSources, ReadProgress};
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::PathBuf;
use vitest_dedup::cli::ParsedArgs;
use vitest_dedup::config::Config;
use vitest_dedup::corpus::Engine;
use vitest_dedup::discovery::{self, DiscoveredFiles, SourceFile};
use vitest_dedup::exclusions::{self, ExclusionCollector};
use vitest_dedup::framework::vitest::version::Majors;
use vitest_dedup::memory::MemoryRoof;
use vitest_dedup::model::{ExclusionReason, IncompleteCauses};
use vitest_dedup::modes::InlineSuppressionIndex;
use vitest_dedup::vitest_projects::ProjectSet;

/// Read-pass outputs retained through the analysis and report phases.
pub(super) struct ReadState {
    pub(super) causes: IncompleteCauses,
    pub(super) excluded: ExclusionCollector,
    pub(super) diagnostics: Vec<Sanitized>,
    pub(super) diagnostic_files: BTreeSet<PathBuf>,
    pub(super) files_read: usize,
    pub(super) files_refused: usize,
    pub(super) read_errors: usize,
    pub(super) retained_sources: BTreeMap<PathBuf, String>,
    pub(super) inline_suppressions: InlineSuppressionIndex,
    pub(super) roof: MemoryRoof,
}

impl ReadState {
    /// Record discovery's distinct causes and diagnostics without inferring from its aggregate.
    pub(super) fn new(discovered: &DiscoveredFiles, config: &Config, map_incomplete: bool) -> Self {
        let mut state = Self {
            causes: IncompleteCauses {
                discovery_failed: discovered.traversal_failed,
                project_config_degraded: map_incomplete || discovered.project_config_degraded,
                files_too_large: discovered
                    .skipped
                    .iter()
                    .filter(|file| matches!(file.reason, discovery::SkipReason::TooLarge { .. }))
                    .count(),
                ..IncompleteCauses::default()
            },
            excluded: ExclusionCollector::new(&config.root),
            diagnostics: Vec::new(),
            diagnostic_files: BTreeSet::new(),
            files_read: 0,
            files_refused: 0,
            read_errors: 0,
            retained_sources: BTreeMap::new(),
            inline_suppressions: InlineSuppressionIndex::default(),
            roof: MemoryRoof::new(None),
        };
        state.record_discovery(discovered, config);
        state
    }

    /// Sanitize both repository-derived halves and retain only genuinely uncertain exclusions.
    fn record_discovery(&mut self, discovered: &DiscoveredFiles, config: &Config) {
        for skipped in &discovered.skipped {
            self.diagnostics.push(Sanitized::new(&format!(
                "{}: {}",
                crate::display_relative(&skipped.path, &config.root),
                skipped.reason
            )));
            self.diagnostic_files.insert(skipped.path.clone());
            let reason = match skipped.reason {
                discovery::SkipReason::TooLarge { .. } => Some(ExclusionReason::FileTooLarge),
                discovery::SkipReason::NotInVitestProject { .. } if skipped.degraded => {
                    Some(ExclusionReason::ProjectConfigUnreadable)
                }
                _ => None,
            };
            if let Some(reason) = reason {
                self.excluded.record(exclusions::unparsed_file(
                    crate::relativize_test_path(&skipped.path, &config.root),
                    reason,
                    &skipped.reason.to_string(),
                ));
            }
        }
        // Traversal failures have no attributable file and do not inflate the distinct-file count.
        for error in &discovered.errors {
            self.diagnostics.push(Sanitized::new(error));
        }
    }
}

/// Borrow the existing live analysis authorities; helpers exist only for this pass.
pub(super) struct LivePass<'a> {
    pub(super) args: &'a ParsedArgs,
    pub(super) config: &'a Config,
    pub(super) projects: &'a ProjectSet,
    pub(super) majors: &'a mut Majors,
    pub(super) engine: &'a mut Engine,
    pub(super) state: &'a mut ReadState,
    pub(super) globals: bool,
    pub(super) retain_sources: bool,
    pub(super) helpers: HelperSources<'a>,
}

impl<'a> LivePass<'a> {
    /// Preserve whole-file memory boundaries and drop helper identities immediately afterward.
    pub(super) fn run(
        mut self,
        discovered: &DiscoveredFiles,
        resident: &mut impl FnMut() -> Option<u64>,
        stderr: &mut impl Write,
    ) -> Result<()> {
        for (index, file) in discovered.files.iter().enumerate() {
            if index > 0
                && crate::extraction_exceeds_roof(
                    &self.state.roof,
                    self.engine,
                    &self.state.inline_suppressions,
                    &mut *resident,
                )
            {
                self.stop(&discovered.files[index..], stderr)?;
                break;
            }
            if let Some(source) = self.source(file, stderr)? {
                self.read(file, source);
            }
        }
        Ok(())
    }

    /// Record every unread remainder before emitting the same bounded memory-stop advice.
    fn stop(&mut self, remaining: &[SourceFile], stderr: &mut impl Write) -> Result<()> {
        self.state.causes.files_over_memory_budget = remaining.len();
        for skipped in remaining {
            self.state.excluded.record(exclusions::unparsed_file(
                crate::relativize_test_path(&skipped.path, &self.config.root),
                ExclusionReason::MemoryBudget,
                "the memory budget was reached before this file was analyzed",
            ));
        }
        ReadProgress::new(self.state.files_read, remaining.len()).write_roof_diagnostic(
            stderr,
            "analysis",
            self.args.memory_budget_mib,
        )
    }

    /// Bound reads even when discovery's size snapshot has gone stale; failures remain nonfatal.
    fn source(&mut self, file: &SourceFile, stderr: &mut impl Write) -> Result<Option<String>> {
        match discovery::read_bounded(&file.path, discovery::MAX_SOURCE_FILE_BYTES) {
            Ok(Some(source)) => Ok(Some(source)),
            Ok(None) => {
                self.refuse(file, stderr, ReadFailure::TooLarge)?;
                Ok(None)
            }
            Err(error) => {
                self.refuse(file, stderr, ReadFailure::Unreadable(error))?;
                Ok(None)
            }
        }
    }

    /// Emit a read failure before its cause and exclusion, preserving writer-error precedence.
    fn refuse(
        &mut self,
        file: &SourceFile,
        stderr: &mut impl Write,
        failure: ReadFailure,
    ) -> Result<()> {
        let display = crate::display_relative(&file.path, &self.config.root);
        let (message, reason, detail) = match failure {
            ReadFailure::TooLarge => (
                format!(
                    "skipping {display}: exceeds the {} byte limit",
                    discovery::MAX_SOURCE_FILE_BYTES
                ),
                ExclusionReason::FileTooLarge,
                "the file exceeds the source-size limit and was not read".to_owned(),
            ),
            ReadFailure::Unreadable(error) => (
                format!("skipping {display}: {error}"),
                ExclusionReason::Unreadable,
                format!("the file could not be read: {error}"),
            ),
        };
        diagnostics::write_read_error(stderr, &mut self.state.read_errors, &message)?;
        match reason {
            ExclusionReason::FileTooLarge => self.state.causes.files_too_large += 1,
            _ => self.state.causes.files_unreadable += 1,
        }
        self.state.excluded.record(exclusions::unparsed_file(
            crate::relativize_test_path(&file.path, &self.config.root),
            reason,
            &detail,
        ));
        Ok(())
    }

    /// Retain the exact parser input once, charged only if no helper already retained that path.
    fn retain(&mut self, file: &SourceFile, source: &str) -> usize {
        if self.retain_sources {
            let previous = self.state.retained_sources.insert(
                crate::relativize_test_path(&file.path, &self.config.root),
                source.to_owned(),
            );
            if previous.is_none() {
                return source.len();
            }
        }
        0
    }

    /// Read one source using recorded project globals, then preserve admitted suppression scope.
    fn read(&mut self, file: &SourceFile, source: String) {
        self.state.files_read += 1;
        let mut retained_text = self.retain(file, &source);
        let (globals, unresolved) =
            crate::file_settings::globals(self.args.globals, self.globals, self.projects, file);
        if let Some(reason) = unresolved {
            self.state.diagnostics.push(Sanitized::new(&format!(
                "{}: {reason}",
                crate::diagnostic_path(&file.path, &self.config.root)
            )));
            self.state.diagnostic_files.insert(file.path.clone());
            self.state.causes.files_globals_undetermined += 1;
        }
        let setting = self.setting(file, globals);
        let relative = crate::relativize_test_path(&file.path, &self.config.root);
        let (read, admitted) = self.engine.read_with_admission(
            &file.path,
            &relative,
            &source,
            setting,
            self.args.emit_test_fingerprints,
            unresolved
                .map(|reason| (ExclusionReason::GlobalsUndetermined, reason.to_owned()))
                .into_iter()
                .collect(),
        );
        if admitted {
            self.state.inline_suppressions.scan(&source, &relative);
        }
        let (entry, partial) = (read.excluded_file, read.partial);
        self.state.files_refused += usize::from(!admitted);
        self.helpers.take(
            read.helper_sources,
            &mut self.state.inline_suppressions,
            self.retain_sources
                .then_some((&mut self.state.retained_sources, &mut retained_text)),
        );
        self.record_partial(file, entry, partial);
        self.state.roof.charge(&[], retained_text);
    }

    /// Preserve each live Setting dimension and the in-source benchmark exclusion.
    fn setting(&mut self, file: &SourceFile, globals: bool) -> vitest_dedup::corpus::Setting<'a> {
        vitest_dedup::corpus::Setting {
            dialect: vitest_dedup::framework::current().dialect(),
            globals,
            root: &self.config.root,
            benchmarks: file.project_globals.is_none()
                && self.projects.collects_benchmarks(&file.path)
                && self.majors.exports_bench(&file.path),
            formatting: self.majors.formatting(&file.path),
            compare_suite_rows: self
                .config
                .severity(vitest_dedup::model::Rule::DuplicateEachRow)
                != vitest_dedup::model::Severity::Off,
        }
    }

    /// Keep primary per-file diagnostics distinct from the complete recorded exclusion reasons.
    fn record_partial(
        &mut self,
        file: &SourceFile,
        entry: Option<vitest_dedup::model::ExcludedFile>,
        partial: bool,
    ) {
        if let (true, Some(entry)) = (partial, &entry) {
            self.state.diagnostics.push(Sanitized::new(&format!(
                "{}: {}",
                crate::display_relative(&file.path, &self.config.root),
                entry.detail
            )));
            self.state.diagnostic_files.insert(file.path.clone());
        }
        self.state.excluded.extend(entry);
        self.state.causes.files_partially_read += usize::from(partial);
    }
}

/// The two bounded-reader failures retain distinct causes, messages and exclusions.
enum ReadFailure {
    TooLarge,
    Unreadable(std::io::Error),
}
