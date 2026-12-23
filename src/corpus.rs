//! The tests of a run, each keyed for comparison or excluded with a stated reason.
//!
//! One [`TestCase`] per test site and table row. A test is either compared, carrying a same-file
//! key and a cross-file key, or excluded, carrying the [`Exclusion`] that says why: no test is
//! dropped without one. Rules read this record and never the syntax.

mod case_admission;
mod case_limit;
mod case_names;
mod case_options;
mod case_reader;
mod case_rows;
mod context;
mod engine;
mod exclusion;
mod file_facts;
mod file_read;
mod frame_admission;
mod hooks;
mod imported;
mod memory;
mod read_report;
mod recording;
pub mod records;
mod runners;
mod suites;
mod table_frames;
pub use exclusion::Exclusion;
use file_read::read_parsed;
pub use hooks::{Hook, Hooks};
use read_report::at_span;
use recording::RecordRead;

use crate::exclusions;
use crate::framework::{Dialect, Registers};
use crate::inventory::{self, ImportLimit, Reach, Site, SiteKind};
use crate::lang::{self, Lines, NodeId, Refusal};
use crate::model::{BlindFile, ExcludedFile, ExclusionReason, Position, Span};
use crate::normal::{self, digest, Normalizer, Structure};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

impl TestCase {
    /// Which execution of its declaration this case is (see [`crate::model::Invocation`]).
    pub fn invocation(&self) -> crate::model::Invocation {
        let origin = self.origin.as_ref()?;
        (!origin.call.is_empty()).then(|| {
            (
                origin
                    .registration_files
                    .first()
                    .cloned()
                    .unwrap_or_default(),
                origin.call.clone(),
            )
        })
    }

    /// Runtime case identity keeps enclosing suite multiplicity separate from a written row.
    pub fn gate_row(&self) -> Option<usize> {
        self.runtime_row.or(self.row)
    }

    /// The quality gate's identity for this record, declared at `location`, weighted by the
    /// proved iterations of its enclosing loops: every iteration is in or out of a finding together,
    /// so one entry stands for them all without allocating one per iteration.
    pub fn gate_case(&self, location: crate::model::Location) -> crate::model::GateCase {
        (
            location,
            self.gate_row(),
            self.invocation(),
            self.iterations,
        )
    }

    /// Whether the quality gate's denominator counts this case: every runtime test, compared or
    /// not, except a benchmark, a placeholder for what a wrapper call or module load registers,
    /// and a todo with no callback.
    pub fn gate_eligible(&self) -> bool {
        !self.bodyless
            && !self.benchmark
            && !matches!(
                self.exclusion,
                Some(Exclusion::Benchmark | Exclusion::RegisteredElsewhere | Exclusion::NoCallback)
            )
    }
}

/// One test, one row of a test table, or a suite in the separate suite population.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Origin {
    /// The source module spelling the declaration, relative to the analysis root.
    pub path: PathBuf,
    /// Caller modules whose registrations own this declaration's executions.
    pub registration_files: Vec<PathBuf>,
    /// The registering calls that ran the template, by start byte, outermost first: two
    /// invocations of one template with equal arguments, or two nested calls inside one, are
    /// distinct runtime cases. Empty when the case was not produced through an invocation.
    pub call: Vec<u32>,
}

/// One test, one row of a test table, or a suite in the separate suite population.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestCase {
    /// Flattened enclosing-suite/child-row ordinal for the quality gate, not a written row index.
    pub runtime_row: Option<usize>,
    /// Ancestor suite declarations and their invocation ordinals.
    pub suite_rows: Vec<(u32, usize)>,
    /// A declaration outside the file that registers it; absent for ordinary inline tests.
    pub origin: Option<Origin>,
    /// Optional owned normalization evidence, retained only for diagnostic records.
    pub views: Option<Box<records::Views>>,
    /// The registering call.
    pub span: Span,
    /// The title in [`crate::lang::text`]'s lossless encoding, when the source spells it.
    pub title: Option<String>,
    /// The suite path joined with the title the way a report spells a participant, when every
    /// segment is a literal the source spells. Retains the same lossless encoding as `title`.
    pub full_title: Option<String>,
    /// Proven lossless title segments for name comparison, distinct from display text or raw patterns.
    /// None when any segment, row rendering or registration multiplicity is unknown.
    pub name: Option<Vec<String>>,
    /// Which row of its table, when it has one.
    pub row: Option<usize>,
    /// Declaration-local class of proven callback inputs and a supported rendered row title.
    pub row_class: Option<u64>,
    /// Equal for two tests of one file claimed to be duplicates.
    pub key: u64,
    /// Equal for two tests of different files claimed to be duplicates.
    pub module_key: u64,
    /// The normal body's digest: equal for equal text, differing whenever the bodies do, so a
    /// rule that keys on behavior can require the bodies to differ first.
    pub body: u64,
    /// Same-file consolidation key: literal-shaped body under exact context and modifiers.
    /// Absent without behavior or with source-sensitive assertions, unknown selectors or lossy text.
    pub parameterization_key: Option<u64>,
    /// The body's behavior trace, one 128-bit digest per event in source order.
    pub trace: Vec<u128>,
    /// Ordinary behavior steps; opaque binding accounting cannot make a rule eligible.
    pub ordinary_events: usize,
    /// Whether the trace read the body to the end. A rule keyed on the trace must skip a case
    /// where it did not, and say so: a trace with a hole is no evidence either way. Rules keyed on
    /// the flat form do not read it.
    pub trace_complete: bool,
    /// True only when the file's binding-pattern allowance prevented this test's trace from running.
    pub binding_limited: bool,
    /// Equal for two tests of one file the near-duplicate rule may pair: chain, expected
    /// failure, options, unbound row cells, context and callback form — everything two
    /// near-duplicates must agree on before their events are compared at all.
    pub similarity_key: u64,
    /// Subsumption context, callback form and unresolved row inputs; absent for placeholder bodies
    /// and for a test expected to fail, by its own declaration or an enclosing suite's.
    pub subsumption_key: Option<u64>,
    /// Whether the callback's arrow and `function` forms act on the same object, and which was
    /// written when they do not.
    pub callback_form: normal::CallbackForm,
    /// Whether a `skip`/`todo` chain or literal option, on the test or an enclosing suite, keeps it
    /// from running ([`normal::Activation::inert`]).
    pub inert: bool,
    /// Whether it is not proved to run: [`Self::inert`], or a `skip`/`todo` chain or option, read
    /// or not (`{ skip: flag }`), on the test or an enclosing suite.
    pub may_skip: bool,
    /// Whether the declaration has no callback, so Vitest reports it as a todo: decided apart from
    /// which exclusion wins, since another refusal can be recorded first.
    pub bodyless: bool,
    /// Whether it is a benchmark: compared only with benchmarks, and outside the quality gate.
    pub benchmark: bool,
    /// Proved loop iterations for this registration (see [`normal::Population`]), or one
    /// placeholder when a capped registration's execution is unproved.
    pub iterations: u32,
    /// Invocations represented by a table cutoff; one placeholder if registration is unproved.
    pub table_instances: Option<usize>,
    /// Why it is not compared, if it is not.
    pub exclusion: Option<Exclusion>,
    /// The file's formatting, when a row title of this registration or an enclosing table suite
    /// was refused only because that major's rendering is not supported yet.
    pub unsupported: Option<crate::framework::Formatting>,
}

impl TestCase {
    /// The declaration's source path, independently of which file registers this execution.
    pub fn declaration_path<'a>(&'a self, registered_in: &'a Path) -> &'a Path {
        self.origin
            .as_ref()
            .map_or(registered_in, |origin| origin.path.as_path())
    }

    /// Whether it runs the hooks around it as evidence for a hook chain: a test that runs, kept
    /// out of comparison at most because what it reads depends on which tests ran first. That
    /// changes what the test observes, not whether two identical hook writes repeat each other.
    pub fn witnesses_hooks(&self) -> bool {
        !self.inert && matches!(self.exclusion, None | Some(Exclusion::OrderDependentState))
    }
}

/// A registration site, as the inventory reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SiteRecord {
    /// The dialect's name for what it registers (`describe` for a suite), `wrapper`,
    /// `hook-wrapper` (a wrapper that registers only hooks) or `module-load`.
    pub kind: &'static str,
    /// 1-based line of the position Vitest reports.
    pub line: u32,
    /// The first line a transform's source map may place it on.
    pub line_from: u32,
    /// 1-based UTF-16 column.
    pub column: u32,
    /// The callee chain past the registration name.
    pub chain: String,
}

/// What the corpus holds for one file.
#[derive(Clone, Debug, Default)]
pub struct FileCorpus {
    /// Module-wide uncertainty, retained even when no static test site was found.
    pub context_refusals: Vec<Exclusion>,
    /// The first import cutoff, when [`Exclusion::ImportLimit`] is a context refusal.
    pub(crate) import_limit: Option<ImportLimit>,
    /// Exact helper source snapshots used during expansion, once per relative source path.
    pub helper_sources: Vec<(PathBuf, String)>,
    /// Hook declarations and distinct lifecycle chains, separate from executable tests.
    pub hooks: Hooks,
    /// Its tests, in source order, rows in table order.
    pub tests: Vec<TestCase>,
    /// Comparable whole suites, separate from executable tests and exclusion counts.
    pub suites: Vec<TestCase>,
    /// Its registration sites and module loads.
    pub sites: Vec<SiteRecord>,
    /// Known hook declarations, including those outside the redundancy proof population.
    pub diagnostic_hooks: Vec<(PathBuf, records::DiagnosticHook)>,
    /// Table declarations for which normalization proved zero rows.
    pub empty_tables: usize,
    /// Suite containers registered, whether or not a comparable suite came of them.
    pub containers: usize,
    /// Parse errors the parser recovered from.
    pub parse_errors: usize,
}

impl FileCorpus {
    /// Excluded tests per reason.
    pub fn exclusions(&self) -> BTreeMap<Exclusion, usize> {
        let mut counts = BTreeMap::new();
        for exclusion in self.tests.iter().filter_map(|test| test.exclusion) {
            *counts.entry(exclusion).or_default() += 1;
        }
        counts
    }
}

/// Maximum test and benchmark cases expanded from tables per root test file.
const MAX_TABLE_CASES_PER_FILE: usize = 65_536;

/// Caches one run shares across its files and the current file's table work.
#[derive(Debug)]
pub struct Run {
    sources: lang::Sources,
    diagnostics: bool,
    binding_work: crate::behavior::BindingWork,
    diagnostic_binding_work: crate::behavior::BindingWork,
    tables: table_frames::TableWork,
    diagnostic_tables: table_frames::TableWork,
    modules: inventory::Modules,
    exports: normal::Exports,
}

impl Default for Run {
    fn default() -> Self {
        Self::with_sources(lang::Sources::default())
    }
}

impl Run {
    /// Pin every import consumer to the same view, keeping their caches separate from other runs.
    pub fn with_sources(sources: lang::Sources) -> Self {
        Self {
            modules: inventory::Modules::with_sources(sources.clone()),
            exports: normal::Exports::with_sources(sources.clone()),
            sources,
            diagnostics: false,
            binding_work: Default::default(),
            diagnostic_binding_work: Default::default(),
            tables: Default::default(),
            diagnostic_tables: Default::default(),
        }
    }

    /// Recovery discards uncertain cached answers without changing the source authority.
    fn clear(&mut self) {
        *self = Self::with_sources(self.sources.clone());
    }
}

/// What a file is read with.
#[derive(Clone, Copy, Debug)]
pub struct Setting<'a> {
    /// The framework's API.
    pub dialect: &'a Dialect,
    /// Whether the file's project enables globals.
    pub globals: bool,
    /// The analysis root.
    pub root: &'a Path,
    /// Whether a top-level `bench` registers here: the file is collected by the benchmark channel
    /// and imports a Vitest that exports `bench`. Otherwise a benchmark stays excluded.
    pub benchmarks: bool,
    /// How the file's Vitest formats row titles.
    pub formatting: crate::framework::Formatting,
    /// Whether the enabled row rule consumes comparisons of enclosing suite invocations.
    pub compare_suite_rows: bool,
}

#[cfg(test)]
impl<'a> Setting<'a> {
    /// Vitest 5 under `root`, without globals or benchmarks.
    pub(crate) fn vitest5(root: &'a Path) -> Self {
        Self {
            dialect: &crate::framework::vitest::DIALECT,
            globals: false,
            root,
            benchmarks: false,
            formatting: crate::framework::Formatting::Vitest5,
            compare_suite_rows: true,
        }
    }
}

/// The site's kind as a report spells it: the dialect's own name for what it registers.
fn site_kind(dialect: &Dialect, kind: SiteKind) -> &'static str {
    match kind {
        SiteKind::Registers(registers) => dialect
            .registrations
            .iter()
            .find(|registration| registration.registers == registers)
            .map_or("registration", |registration| registration.canonical),
        SiteKind::Wrapper(Reach::Tasks) => "wrapper",
        SiteKind::Wrapper(Reach::Hooks | Reach::Hook) => "hook-wrapper",
    }
}

/// A source declaration before any rule-specific equality or invocation proof.
fn unkeyed_case(span: Span, title: Option<String>, exclusion: Option<Exclusion>) -> TestCase {
    TestCase {
        runtime_row: None,
        suite_rows: Vec::new(),
        origin: None,
        views: None,
        span,
        title,
        full_title: None,
        name: None,
        row: None,
        row_class: None,
        key: 0,
        module_key: 0,
        body: 0,
        parameterization_key: None,
        trace: Vec::new(),
        ordinary_events: 0,
        trace_complete: false,
        binding_limited: false,
        similarity_key: 0,
        subsumption_key: None,
        callback_form: normal::CallbackForm::Interchangeable,
        inert: false,
        may_skip: false,
        bodyless: false,
        benchmark: false,
        iterations: 1,
        table_instances: None,
        exclusion,
        unsupported: None,
    }
}

/// Reads one test file into the corpus.
pub fn file(
    path: &Path,
    source: &str,
    setting: Setting,
    run: &mut Run,
) -> Result<FileCorpus, Refusal> {
    run.tables = Default::default();
    run.diagnostic_tables = Default::default();
    let parsed = lang::parse_project(path, source, &run.sources, setting.root)?;
    run.binding_work = Default::default();
    run.diagnostic_binding_work = Default::default();
    read_parsed(
        runners::Module {
            path,
            source,
            parsed: &parsed,
        },
        setting,
        run,
        None,
    )
}

/// The engine inside the shell's file loop: what it read, summed over the run.
#[derive(Debug, Default)]
pub struct Engine {
    /// Hook declarations and chains per relative file.
    hooks: Vec<(PathBuf, Hooks)>,
    run: Run,
    /// Tests read, rows counted one each.
    pub tests: usize,
    /// The tests the quality gate's denominator counts: see [`TestCase::gate_eligible`].
    pub eligible: usize,
    /// Tests left unresolved: excluded for a reason that has a report code.
    pub unresolved: usize,
    /// Test-row or suite-row analysis stopped at the file's table allowance.
    table_expansion_exhausted: bool,
    /// Proven empty table declarations, independently of executable test counts.
    pub empty_tables: usize,
    /// Suite containers registered, whether or not a comparable suite came of them.
    pub containers: usize,
    /// Registration sites, by the file's path relative to the root, when they are kept.
    sites: Vec<(PathBuf, SiteRecord)>,
    diagnostic_hooks: Vec<(PathBuf, records::DiagnosticHook)>,
    /// Each file's cases, by the file's path relative to the root: what the rules read once
    /// every file has been read. Retained payload and capacity feed the memory roof.
    files: Vec<(PathBuf, Vec<TestCase>)>,
    /// Comparable suite containers, retained separately from the executable population.
    suites: Vec<(PathBuf, Vec<TestCase>)>,
    /// Files every test of which is unresolved.
    blind: Vec<BlindFile>,
    /// Files with nothing to compare whose only declarations are tables proved to have no rows.
    proven_empty: Vec<PathBuf>,
    /// Owned element heaps, excluding outer vector spines and separately measured caches.
    retained: crate::memory::EngineBytes,
}

/// One file's shell-facing diagnostics and exact helper snapshots, before optional retention.
#[derive(Debug)]
pub struct FileRead {
    /// The file's exclusion entry, if any part was not comparable.
    pub excluded_file: Option<ExcludedFile>,
    /// Parsing or extraction read only part of the file.
    pub partial: bool,
    /// Exact source used by imported declarations, for directives and optional HTML snippets.
    pub helper_sources: Vec<(PathBuf, String)>,
}

/// Why a file's read did not finish.
#[derive(Debug)]
enum Failure {
    /// The thread it runs on could not be started.
    Start(String),
    /// It panicked and was recovered.
    Panicked,
}

#[cfg(test)]
mod tests;
