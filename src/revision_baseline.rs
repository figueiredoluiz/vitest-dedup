//! Historical baseline orchestration over the existing committed source view.
use anyhow::Result;
use std::io::Write;
use std::sync::Arc;
use vitest_dedup::cli::ParsedArgs;
use vitest_dedup::config::Config;
use vitest_dedup::corpus::Engine;
use vitest_dedup::framework::vitest::version::Majors;
use vitest_dedup::memory::MemoryRoof;
use vitest_dedup::model::{Finding, IncompleteCauses, Rule, Severity};
use vitest_dedup::modes::{
    self, InlineSuppressionIndex, RevisionFiles, RevisionRoots, RevisionSource,
};
use vitest_dedup::reporters::terminal_safe;
use vitest_dedup::vitest_projects::ProjectSet;

/// Current-run inputs deliberately reused by the contained historical pass.
pub(super) struct HistoricalBaseline<'a> {
    pub(super) args: &'a ParsedArgs,
    pub(super) config: &'a Config,
    pub(super) projects: &'a ProjectSet,
    pub(super) current_majors: &'a mut Majors,
    pub(super) globals: bool,
    pub(super) changed_path_bytes: usize,
}

/// The original historical allocations, retained through allowance construction.
struct CommittedPass<'a> {
    engine: Engine,
    suppressions: InlineSuppressionIndex,
    helpers: crate::read_pass::HelperSources<'a>,
    base_majors: Majors,
    revision_files: Arc<RevisionFiles>,
    causes: IncompleteCauses,
    roof: MemoryRoof,
    files: usize,
}

impl<'a> HistoricalBaseline<'a> {
    /// Read the selected revision and publish the same allowance and diagnostics.
    pub(super) fn run(
        mut self,
        revision: &str,
        resident: &mut impl FnMut() -> Option<u64>,
        stderr: &mut impl Write,
    ) -> Result<modes::Baseline> {
        let (roots, mut pass) = self.prepare(revision)?;
        let unread = roots.visit(|source| pass.read(&mut self, source, resident))?;
        if unread > 0 {
            pass.causes.files_over_memory_budget = unread;
            crate::read_pass::ReadProgress::new(pass.files, unread).write_roof_diagnostic(
                stderr,
                "base revision",
                self.args.memory_budget_mib,
            )?;
        }
        pass.finish(&self, revision, stderr)
    }

    /// Prepare the same committed namespace, engine and per-pass bookkeeping in order.
    fn prepare(&self, revision: &str) -> Result<(RevisionRoots, CommittedPass<'a>)> {
        let config = self.config;
        let roof = crate::memory_roof(self.args, self.changed_path_bytes);
        let (revision_files, roots) = RevisionFiles::load_with_roots(
            &config.root,
            revision,
            crate::memory_budget_bytes(self.args)
                .map(|budget| budget.saturating_sub(self.changed_path_bytes as u64)),
            &config.include,
            &config.exclude,
        )?;
        let engine = Engine::with_sources(vitest_dedup::lang::Sources::committed(
            revision_files.clone(),
        ));
        let suppressions = InlineSuppressionIndex::default();
        let helpers = crate::read_pass::HelperSources::new(&config.root);
        let base_majors = Majors::committed(
            &config.root,
            self.args.vitest_major.or(config.vitest_major),
            revision_files.clone(),
        );
        Ok((
            roots,
            CommittedPass {
                engine,
                suppressions,
                helpers,
                base_majors,
                revision_files,
                causes: IncompleteCauses::default(),
                roof,
                files: 0,
            },
        ))
    }
}

impl CommittedPass<'_> {
    /// Admit one committed root, record its helpers/causes and apply the existing roof.
    fn read(
        &mut self,
        input: &mut HistoricalBaseline<'_>,
        source: RevisionSource,
        resident: &mut impl FnMut() -> Option<u64>,
    ) -> Result<bool> {
        self.files += 1;
        let config = input.config;
        let path = config.root.join(&source.relative);
        self.revision_files.regular_root(&path)?;
        let (read, admitted) = self.engine.read_with_admission(
            &path,
            &source.relative,
            &source.content,
            vitest_dedup::corpus::Setting {
                dialect: vitest_dedup::framework::current().dialect(),
                globals: input.globals,
                root: &config.root,
                benchmarks: input.projects.collects_benchmarks(&path)
                    && input.current_majors.exports_bench(&path),
                formatting: self.base_majors.formatting(&path),
                compare_suite_rows: config.severity(Rule::DuplicateEachRow) != Severity::Off,
            },
            false,
            Vec::new(),
        );
        if admitted {
            self.suppressions.scan(&source.content, &source.relative);
        }
        let partial = read.partial;
        self.helpers
            .take(read.helper_sources, &mut self.suppressions, None);
        self.revision_files.ensure_readable()?;
        self.causes.files_partially_read += usize::from(partial);
        self.engine.record_read_causes(&mut self.causes);
        Ok(!crate::extraction_exceeds_roof(
            &self.roof,
            &self.engine,
            &self.suppressions,
            resident,
        ))
    }

    /// Retain auxiliaries until the same final diagnostics and allowance have completed.
    fn finish(
        mut self,
        input: &HistoricalBaseline<'_>,
        revision: &str,
        stderr: &mut impl Write,
    ) -> Result<modes::Baseline> {
        let configuration_degraded = self.revision_files.configuration_degraded();
        self.causes.project_config_degraded |= configuration_degraded;
        let Self {
            engine,
            suppressions,
            helpers: _helpers,
            base_majors: _majors,
            revision_files: _files,
            causes,
            roof: _roof,
            files: _,
        } = self;
        let (mut findings, incomplete) = finish_rules(engine, causes, input.config, &suppressions);
        let _ = vitest_dedup::lang::take_tsconfig_gaps();
        let _ = vitest_dedup::lang::take_package_gaps();
        if configuration_degraded {
            findings.clear();
            writeln!(stderr, "vitest-dedup: unavailable historical package resolution; withholding all revision baseline allowance.")?;
        }
        if incomplete {
            writeln!(
                stderr,
                "vitest-dedup: warning: the {} analysis was incomplete, so the \
                 baseline may be partial and the gate stricter than intended.",
                terminal_safe(revision)
            )?;
        }
        let baseline = modes::baseline_from_findings(&findings);
        writeln!(stderr,
            "vitest-dedup: baseline from {}: {} finding(s) in the base revision are treated as accepted.",
            terminal_safe(revision), baseline.total()
        )?;
        Ok(baseline)
    }
}

/// Finish the historical engine at its original scope boundary, retaining only its findings.
fn finish_rules(
    mut engine: Engine,
    mut causes: IncompleteCauses,
    config: &Config,
    suppressions: &InlineSuppressionIndex,
) -> (Vec<Finding>, bool) {
    let files = engine.take_files();
    let outcome = vitest_dedup::rules::run_with_suppression_index(
        &files,
        engine.suites(),
        engine.hooks(),
        config,
        suppressions,
    );
    outcome.record_limits(&mut causes);
    let finished = vitest_dedup::analysis::finish_indexed_findings(
        outcome.findings,
        causes,
        None,
        None,
        suppressions,
    );
    (finished.findings, finished.causes.any())
}
