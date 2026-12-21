//! CLI phase ordering over existing engine and discovery facts.
use crate::diagnostics::{self, Sanitized};
use crate::live_read::{LivePass, ReadState};
use anyhow::Result;
use std::collections::BTreeSet;
use std::io::Write;
use std::path::PathBuf;
use std::time::Instant;
use vitest_dedup::cli::{ExitCode, ParsedArgs, ReporterKind};
use vitest_dedup::config::Config;
use vitest_dedup::corpus::{Engine, TestCase};
use vitest_dedup::discovery::{self, DiscoveredFiles};
use vitest_dedup::framework::vitest::version::Majors;
use vitest_dedup::memory::MemoryReport;
use vitest_dedup::model::AnalysisResult;
use vitest_dedup::modes::{self, Baseline, ChangedFiles};
use vitest_dedup::reporters::DetectionTiming;
use vitest_dedup::vitest_projects::{self, ProjectSet};

/// Fail-fast mode inputs retained for the complete run.
pub(super) struct Setup {
    args: ParsedArgs,
    config: Config,
    changed: Option<ChangedFiles>,
    baseline: Option<Baseline>,
}

impl Setup {
    /// Reject invalid changed scopes and old baselines before discovery or extraction.
    pub(super) fn new(args: ParsedArgs) -> Result<Self> {
        let config = Config::load(&args.root, args.to_overrides())?;
        let changed = match &args.changed_since {
            Some(revision) => Some(modes::changed_files_since_with_budget(
                &config.root,
                revision,
                crate::memory_budget_bytes(&args),
            )?),
            None => None,
        };
        // Updating replaces the file: an unreadable old baseline must not block its repair.
        let baseline = match (&args.baseline, args.update_baseline) {
            (Some(path), false) => Some(modes::load_baseline(path)?),
            _ => None,
        };
        Ok(Self {
            args,
            config,
            changed,
            baseline,
        })
    }

    /// The changed-scope allocation is charged to both extraction passes.
    fn changed_bytes(&self) -> usize {
        self.changed
            .as_ref()
            .map_or(0, |scope| scope.retained_bytes)
    }

    /// Read the recorded scope, never an empty replacement for a failed listing.
    fn changed_files(&self) -> Option<&BTreeSet<PathBuf>> {
        self.changed.as_ref().map(|scope| &scope.paths)
    }
}

/// Discovery's settings and populations, retained until reporting completes.
struct Discovery {
    projects: ProjectSet,
    majors: Majors,
    files: DiscoveredFiles,
    globals: bool,
    map_incomplete: bool,
}

impl Discovery {
    /// Resolve projects before discovery and root globals, preserving read order.
    fn resolve(setup: &Setup, stderr: &mut impl Write) -> Result<Self> {
        let config = &setup.config;
        let projects = vitest_projects::resolve_projects(&config.root);
        let majors = Majors::new(
            &config.root,
            setup.args.vitest_major.or(config.vitest_major),
        );
        let map_incomplete = write_projects(&projects, stderr)?;
        let project_scoping = projects.config_found.then_some(&projects);
        let files = discovery::discover(config, project_scoping)?;
        let globals = if setup.args.globals {
            true
        } else {
            let analysis_root = config.root.clone();
            crate::globals_diagnostic::write(
                stderr,
                vitest_dedup::vitest_config::detect_globals_with_projects(
                    &config.root,
                    Some(&projects),
                ),
                &analysis_root,
            )?
        };
        Ok(Self {
            projects,
            majors,
            files,
            globals,
            map_incomplete,
        })
    }
}

/// Keep partial project maps distinct from the ordinary absence of configuration.
fn write_projects(projects: &ProjectSet, stderr: &mut impl Write) -> Result<bool> {
    if projects.config_found {
        for diagnostic in &projects.diagnostics {
            writeln!(stderr, "vitest-dedup: {}", Sanitized::new(diagnostic))?;
        }
    }
    let incomplete =
        projects.config_found && (projects.has_unresolved_entries || projects.truncated);
    if incomplete {
        writeln!(
            stderr,
            "vitest-dedup: the Vitest project map is incomplete{}; files it could not attribute \
             were matched against the built-in defaults instead, so a project's `globals` or \
             `include` may have been missed.",
            if projects.truncated {
                " (truncated at a project discovery limit)"
            } else {
                ""
            }
        )?;
    }
    Ok(incomplete)
}

/// The original engine and caller-owned diagnostic/RSS resources for one invocation.
pub(super) struct Run<'a, R> {
    pub(super) setup: &'a Setup,
    pub(super) engine: Engine,
    pub(super) resident: &'a mut R,
    pub(super) stderr: &'a mut std::io::Stderr,
}

impl<R: FnMut() -> Option<u64>> Run<'_, R> {
    /// Compose phases without moving timing, memory sampling or report error boundaries.
    pub(super) fn execute(mut self) -> Result<ExitCode> {
        let metrics = !self.setup.args.no_metrics
            && self.setup.args.reporters.contains(&ReporterKind::Terminal);
        let discovery_started = metrics.then(Instant::now);
        let mut discovered = Discovery::resolve(self.setup, self.stderr)?;
        let discovery_time = discovery_started.map(|started| started.elapsed());
        let baseline = self.historical(&mut discovered)?;
        let parsing_started = metrics.then(Instant::now);
        let mut read = self.read(&mut discovered)?;
        read.causes.missing_prerequisites =
            vitest_dedup::prerequisites::assess_recorded(&self.setup.config.root);
        diagnostics::write_read_omissions(self.stderr, read.read_errors)?;
        read.causes.nothing_read |= crate::read_pass::ExtractionSummary::new(
            discovered.files.files.len(),
            read.files_read,
            read.files_refused,
        )
        .write_empty_diagnostic(self.stderr, &self.engine, &self.setup.config.root)?;
        let memory = self
            .setup
            .args
            .debug_memory
            .then(|| self.engine.memory_report(read.files_read));
        let parsing_time = parsing_started.map(|started| started.elapsed());
        let analysis_started = metrics.then(Instant::now);
        let analyzed = self.analyze(&mut read, baseline.as_ref(), memory);
        let timing = discovery_time.zip(parsing_time).zip(analysis_started).map(
            |((discovery, parsing), started)| {
                DetectionTiming::new(discovery, parsing, started.elapsed())
            },
        );
        self.write(read, analyzed, timing)
    }

    /// Historical extraction reuses current project/globals decisions and committed formatting.
    fn historical(&mut self, discovered: &mut Discovery) -> Result<Option<Baseline>> {
        match &self.setup.args.baseline_from_ref {
            Some(revision) => Ok(Some(
                crate::revision_baseline::HistoricalBaseline {
                    args: &self.setup.args,
                    config: &self.setup.config,
                    projects: &discovered.projects,
                    current_majors: &mut discovered.majors,
                    globals: discovered.globals,
                    changed_path_bytes: self.setup.changed_bytes(),
                }
                .run(revision, self.resident, self.stderr)?,
            )),
            None => Ok(None),
        }
    }

    /// Retain outputs through reporting; helper identities die at the live-pass boundary.
    fn read(&mut self, discovered: &mut Discovery) -> Result<ReadState> {
        let mut read = ReadState::new(
            &discovered.files,
            &self.setup.config,
            discovered.map_incomplete,
        );
        let retain_sources = self.setup.args.reporters.contains(&ReporterKind::Html);
        let helpers = crate::read_pass::HelperSources::new(&self.setup.config.root);
        read.roof = crate::memory_roof(&self.setup.args, self.setup.changed_bytes());
        LivePass {
            args: &self.setup.args,
            config: &self.setup.config,
            projects: &discovered.projects,
            majors: &mut discovered.majors,
            engine: &mut self.engine,
            state: &mut read,
            globals: discovered.globals,
            retain_sources,
            helpers,
        }
        .run(&discovered.files, self.resident, self.stderr)?;
        Ok(read)
    }

    /// Finish existing rules and modes while retaining the original engine file population.
    fn analyze(
        &mut self,
        read: &mut ReadState,
        baseline: Option<&Baseline>,
        memory: Option<MemoryReport>,
    ) -> Analyzed {
        let files = self.engine.take_files();
        let outcome = vitest_dedup::rules::run_with_suppression_index(
            &files,
            self.engine.suites(),
            self.engine.hooks(),
            &self.setup.config,
            &read.inline_suppressions,
        );
        outcome.record_limits(&mut read.causes);
        self.engine.record_read_causes(&mut read.causes);
        let mut finished = vitest_dedup::analysis::finish_indexed_findings(
            outcome.findings,
            std::mem::take(&mut read.causes),
            self.setup.changed_files(),
            self.setup.baseline.as_ref().or(baseline),
            &read.inline_suppressions,
        );
        finished.modes.suppressions_applied += outcome.inline_suppressed;
        Analyzed {
            result: result(&self.engine, read, finished),
            files,
            memory,
        }
    }
}

/// Analysis output plus the exact populations retained until report completion.
struct Analyzed {
    result: AnalysisResult,
    files: Vec<(PathBuf, Vec<TestCase>)>,
    memory: Option<MemoryReport>,
}

impl Analyzed {
    /// Render recorded diagnostic populations after all reports are flushed.
    fn write_diagnostics(
        &self,
        read: &ReadState,
        setup: &Setup,
        stderr: &mut impl Write,
    ) -> Result<()> {
        diagnostics::write_run(
            stderr,
            &diagnostics::RunDiagnostics {
                result: &self.result,
                unresolved_tests: self.result.unresolved_tests,
                total_tests: self.result.tests_analyzed,
                changed: setup
                    .args
                    .changed_since
                    .as_deref()
                    .zip(setup.changed_files().map(BTreeSet::len)),
                baseline: setup
                    .args
                    .baseline
                    .as_deref()
                    .filter(|_| !setup.args.update_baseline),
                diagnostics: &read.diagnostics,
                files_with_diagnostics: read.diagnostic_files.len(),
            },
        )?;
        Ok(())
    }
}

/// Assemble the public result from the same engine facts and modes, consuming exclusions.
fn result(
    engine: &Engine,
    read: &mut ReadState,
    finished: vitest_dedup::analysis::FinishedFindings,
) -> AnalysisResult {
    let (excluded_files, exclusions) = std::mem::take(&mut read.excluded).finish();
    AnalysisResult {
        had_error_finding: finished.had_error_finding,
        error_cases: finished.error_cases,
        unresolved_tests: engine.unresolved,
        blind_files: engine.blind_files(),
        excluded_files,
        exclusions,
        findings: finished.findings,
        tests_analyzed: engine.tests,
        eligible_cases: engine.eligible,
        files_analyzed: read.files_read,
        incomplete_causes: finished.causes,
        modes: finished.modes,
    }
}

mod output;
