//! The tests of a run, each keyed for comparison or excluded with a stated reason.
//!
//! One [`TestCase`] per test site and table row. A test is either compared, carrying a same-file
//! key and a cross-file key, or excluded, carrying the [`Exclusion`] that says why: no test is
//! dropped without one. Rules read this record and never the syntax.

mod hooks;
mod memory;
pub mod records;
mod runners;
mod suites;
mod table_frames;
pub use hooks::{Hook, Hooks};

use crate::exclusions;
use crate::framework::{Dialect, Registers};
use crate::inventory::{self, ImportLimit, Reach, Site, SiteKind};
use crate::lang::{self, Lines, NodeId, Refusal};
use crate::model::{BlindFile, ExcludedFile, ExclusionReason, Position, Span};
use crate::normal::{self, digest, Normalizer, Structure};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

/// Why a test is left out of comparison.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Exclusion {
    /// It is registered inside a function that is neither a suite body nor an iteration callback,
    /// so what registers it, and how often, depends on a caller.
    RegisteredInsideFunction,
    /// Its callback has an empty body.
    EmptyBody,
    /// It has no callback: nothing after the title but options or literals, which Vitest marks
    /// `todo`.
    NoCallback,
    /// A spread argument, or a callee the analysis cannot read, may hide the callback that runs.
    UnreadableCallback,
    /// A tagged row's cells or callback bindings have no complete primitive proof.
    UnprovedTableRow,
    /// The next table invocation would exceed this root file's expanded case allowance.
    TableCaseLimit,
    /// It reads state another test writes, a hook accumulates, or a hook sets outside its own
    /// lifecycle.
    OrderDependentState,
    /// Its body is deeper than the normal form reads, so it can match nothing.
    TruncatedBody,
    /// Its callback is passed by name, not written inline: whether that binding is reassigned, or
    /// shared with another test, decides what runs.
    NamedCallback,
    /// It is a benchmark, which is not compared yet.
    Benchmark,
    /// A wrapper call, a module load or a registration function read as a value registers it: the
    /// file does not spell the tests, nor how many there are, so one is counted per site.
    RegisteredElsewhere,
    /// A runner's effects on its calling scope have no complete invocation proof.
    UnprovedRunner,
    /// Direct eval can observe or change bindings outside the static reference graph.
    DynamicBindings,
    /// A module the file imports could not be parsed, so what it exports, and registers, is
    /// unknown.
    UnreadableImport,
    /// The file's imports and re-exports reach distinct helpers that register on load, at least
    /// one of them only through a re-export that records no load; how many tests they register
    /// together is not read, so the registrations the analyzer could not establish as loaded are
    /// not counted. A load it established stays counted.
    MultipleConditionalLoads,
    /// The file reaches more conditional registration helpers than the provider tracker retains.
    ConditionalProviderLimit,
    /// Import analysis stopped at a depth or aggregate work bound.
    ImportLimit,
    /// A package manifest the file's imports need could not be read, so what they import is
    /// unknown.
    UnreadableManifest,
    /// A Vitest mock runs where it is written, or a hoisted one is nested where Vitest refuses
    /// the file.
    NonHoistedMock,
    /// A hoisted mock factory is not written as an inline function.
    UnreadableMockFactory,
    /// A fixture value requires evaluating user code the analyzer does not model.
    UnreadableFixture,
    /// The declaration title cannot be proved, so neither its name nor invocation is comparable.
    UnresolvedTitle,
    /// An enclosing suite's row inputs or bounded population could not be proved.
    UnprovedSuiteRow,
    /// A registration option may set the number of body invocations to an unknown value.
    UnprovedRepeatCount,
    /// An enclosing loop or iteration callback registers it a number of times not proved.
    UnprovedLoopPopulation,
}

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

impl Exclusion {
    /// The report's reason code and sentence, for an exclusion that leaves a test unresolved;
    /// `None` for a test with nothing to compare.
    pub fn reason(self) -> Option<(ExclusionReason, &'static str)> {
        match self {
            Self::UnprovedRepeatCount => Some((ExclusionReason::UnresolvedContext,
                "the effective number of test body invocations could not be proved")),
            Self::UnprovedLoopPopulation => Some((ExclusionReason::UnresolvedContext,
                "how many times an enclosing loop registers this test could not be proved")),
            Self::UnprovedTableRow=>Some((ExclusionReason::UnresolvedContext,
                "the tagged table row's inputs or callback bindings could not be proved")),
            Self::TableCaseLimit => Some((ExclusionReason::UnresolvedContext,
                "the file's table expansion allowance was exhausted; the skipped test or suite rows have unverified inputs")),
            Self::UnprovedSuiteRow=>Some((ExclusionReason::UnresolvedContext,
                "the enclosing suite table's inputs or bounded invocation population could not be proved")),
            Self::RegisteredInsideFunction => Some((
                ExclusionReason::RegisteredInsideFunction,
                "a test is registered inside a function whose caller decides what it registers",
            )),
            Self::OrderDependentState => Some((
                ExclusionReason::OrderDependentState,
                "a test reads state another test writes, a hook accumulates, or a hook outside \
                 its own before-hooks sets, so it depends on which tests ran first",
            )),
            Self::TruncatedBody => Some((
                ExclusionReason::UnresolvedContext,
                "a test's body is deeper than the analyzer reads, so it cannot be compared",
            )),
            Self::UnreadableCallback => Some((
                ExclusionReason::UnreadableCallback,
                "a test's callback is hidden behind a spread argument or an unreadable callee",
            )),
            Self::NamedCallback => Some((
                ExclusionReason::NamedCallback,
                "a test's callback is passed by name, and the analyzer reads only inline callbacks",
            )),
            Self::Benchmark => Some((
                ExclusionReason::UnsupportedBenchmark,
                "a benchmark is counted but not compared yet",
            )),
            Self::RegisteredElsewhere => Some((
                ExclusionReason::RegisteredElsewhere,
                "a wrapper call, a module load or a registration function read as a value \
                 registers tests this file does not spell",
            )),
            Self::UnprovedRunner => Some((
                ExclusionReason::HelperEffectsUnproved,
                "a runner's invocation is unproved; its calling scope is excluded",
            )),
            Self::DynamicBindings => Some((
                ExclusionReason::UnresolvedContext,
                "direct eval can observe or change lexical bindings outside static analysis",
            )),
            Self::UnreadableManifest => Some((
                ExclusionReason::PackageManifestUnreadable,
                "a package manifest the file's imports need could not be read as a UTF-8 regular \
                 file of at most 1 MiB, so what they import is unknown",
            )),
            Self::UnreadableImport => Some((
                ExclusionReason::HelperExportUnreadable,
                "a helper module the file imports could not be parsed, so what it exports and \
                 registers is unknown",
            )),
            Self::ImportLimit => Some((
                ExclusionReason::HelperExportUnreadable,
                "import analysis reached its depth or aggregate work limit, so imported effects \
                 and registrations are unknown",
            )),
            Self::MultipleConditionalLoads => Some((
                ExclusionReason::HelperExportUnreadable,
                "a file reaches more than one conditional registration helper and at least one of \
                 them only through a re-export that records no load, so the registrations the \
                 analyzer could not establish are not counted",
            )),
            Self::ConditionalProviderLimit => Some((
                ExclusionReason::HelperExportUnreadable,
                "conditional registration helper tracking exceeded its limit, so the number of \
                 registrations that could not be established is unknown",
            )),
            Self::NonHoistedMock => Some((
                ExclusionReason::UnresolvedContext,
                "a Vitest mock runs where it is written, or is nested where Vitest refuses the file, so no \
                 file-wide mock state applies",
            )),
            Self::UnreadableMockFactory => Some((
                ExclusionReason::MockFactoryUnreadable,
                "a `vi.mock` factory could not be read, so the tests it governs were excluded",
            )),
            Self::UnreadableFixture => Some((
                ExclusionReason::FixtureUnreadable,
                "a `test.extend` fixture value could not be read, so the tests it governs were excluded",
            )),
            Self::UnresolvedTitle => Some((
                ExclusionReason::UnresolvedContext,
                "the test title could not be resolved, so the declaration cannot be compared",
            )),
            Self::EmptyBody | Self::NoCallback => None,
        }
    }

    /// Whether a test excluded for this reason keeps its name: only its callback is refused, and
    /// a name is read from the registration alone.
    pub fn keeps_name(self) -> bool {
        matches!(self, Self::EmptyBody | Self::NoCallback)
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

/// Whether a benchmark's option argument is plain data: a literal, or an object literal whose
/// every property is a written key with a literal value. Anything else may hold a `setup` or
/// `teardown` that runs around the benchmark, whose effects are not read.
fn plain_options(tree: &lang::Tree, node: NodeId) -> bool {
    let literal = |value: Option<NodeId>| {
        value.is_some_and(|value| tree.kind(tree.inner(value)) == "Literal")
    };
    let entries = tree.list(node, "properties");
    literal(Some(node))
        || (tree.kind(node) == "ObjectExpression"
            && entries.iter().all(Option::is_some)
            && entries.into_iter().flatten().all(|entry| {
                let written = tree.kind(entry) == "Property" && !tree.flag(entry, "computed");
                written && literal(tree.child(entry, "value"))
            }))
}

/// Whether reaching `statement` runs nothing: a function, type or import with bindings, or a
/// declaration whose initializers create nothing, or control flow over primitives that ends where
/// it started (see [`Normalizer::completes_inertly`]). A class runs its decorators, computed keys
/// and static members when declared, so it acts.
fn inert(normalizer: &Normalizer, tree: &lang::Tree, statement: NodeId) -> bool {
    match tree.kind(statement) {
        "FunctionDeclaration"
        | "TSInterfaceDeclaration"
        | "TSTypeAliasDeclaration"
        | "TSDeclareFunction"
        | "EmptyStatement" => true,
        "ImportDeclaration" => !tree.list(statement, "specifiers").is_empty(),
        "VariableDeclaration" | "TSEnumDeclaration" => !normalizer.creates(statement),
        "ExportNamedDeclaration" => tree
            .child(statement, "declaration")
            .is_none_or(|declaration| inert(normalizer, tree, declaration)),
        _ => normalizer.completes_inertly(statement),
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

/// Convert a declaration byte range to the report's one-based UTF-16 coordinates.
fn at_span(lines: &Lines, source: &str, start: u32, end: u32) -> Span {
    let (line, column) = lines.position(source, start);
    let (end_line, end_column) = lines.position(source, end);
    Span {
        start: Position { line, column },
        end: Position {
            line: end_line,
            column: end_column,
        },
        start_byte: start,
        end_byte: end,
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
    read_parsed(path, source, setting, run, &parsed, None)
}

/// Analyze one ordinary file or one already proved registration invocation over its own tree.
fn read_parsed(
    path: &Path,
    source: &str,
    setting: Setting,
    run: &mut Run,
    parsed: &lang::Parsed,
    frame: Option<runners::Frame>,
) -> Result<FileCorpus, Refusal> {
    let mut found = if let Some(found) = frame.as_ref().and_then(|frame| frame.inventory.as_ref()) {
        // The planner reserves this private copy before handing over an invocation frame.
        (**found).clone()
    } else {
        inventory::inventory(
            inventory::Input::new(
                path,
                source,
                parsed,
                inventory::Setting {
                    dialect: setting.dialect,
                    globals: setting.globals,
                    root: setting.root,
                    major: setting.formatting,
                },
            ),
            &mut run.modules,
        )
    };
    // The inventory resolved every import the file makes: a package manifest one of them needed
    // and the bounded reader refused leaves every test of the file unresolved.
    let manifest_refused = frame.is_none() && lang::take_manifest_refusal();
    if let Some(frame) = &frame {
        frame.promote_inventory(parsed, &mut found);
    }
    let expanded = if frame.is_none() && found.import_limit.is_none() {
        runners::expand(path, source, parsed, &found, setting, run)
    } else {
        runners::Batch::default()
    };
    expanded.promote_inventory(parsed, &mut found);
    // Instantiation selects registrations, but every callback in the module still contributes
    // mutation facts used to reject order-dependent comparisons.
    let structure = Structure::of(parsed, &found);
    // Functions holding a `return` of their own: a `let` read in a suite callback such a function
    // registers may see a value the function never finished writing.
    let returning: std::collections::HashSet<NodeId> = parsed
        .tree
        .nodes()
        .filter(|&node| parsed.tree.kind(node) == "ReturnStatement")
        .filter_map(|node| {
            parsed
                .tree
                .ancestors(node)
                .find(|&up| parsed.tree.is_function(up))
        })
        .collect();
    let deferral = normal::titles::Deferral {
        suites: &structure.suites,
        returning: &returning,
    };
    // Registrations through a test function's member (`test.describe`), by call.
    let members: HashMap<NodeId, NodeId> = found
        .sites
        .iter()
        .filter_map(|site| Some((site.node, site.member?)))
        .collect();
    if let Some(frame) = &frame {
        found.sites.retain(|site| frame.sites.contains(&site.node));
        found.loads.clear();
        found.escapes.clear();
    }
    let mut admitted: std::collections::HashSet<_> = expanded
        .calls
        .iter()
        .map(|expansion| expansion.call)
        .collect();
    if let Some(frame) = &frame {
        admitted.extend(frame.registrations.iter().copied());
    }
    let tree = &parsed.tree;
    let lines = Lines::new(source);
    // Registration bindings seed both ordinary and suite-row invocations in the same way.
    let make_normalizer = || {
        let mut normalizer = Normalizer::new(
            path,
            parsed,
            normal::Setting {
                dialect: setting.dialect,
                root: setting.root,
                exports: &run.exports,
                formatting: setting.formatting,
            },
            &structure,
        );
        if let Some(frame) = &frame {
            normalizer = normalizer.for_registration(frame.function, frame.bindings.clone());
        }
        normalizer
    };
    let mut normalizer = make_normalizer();
    // A statement that is a call registering a test, suite or benchmark is that registration, not
    // context; any other statement holding one (a loop, a sequence with setup) is context whole.
    let registration = |statement: NodeId| {
        tree.kind(statement) == "ExpressionStatement"
            && tree
                .child(statement, "expression")
                .is_some_and(|expression| {
                    let call = tree.inner(expression);
                    admitted.contains(&call)
                        || found.sites.iter().any(|site| {
                            site.node == call
                                && matches!(
                                    site.kind,
                                    SiteKind::Registers(
                                        Registers::Test | Registers::Suite | Registers::Bench
                                    )
                                )
                        })
                })
    };

    // Statements that set up a scope: those registering hooks or calling wrappers, and, in a suite
    // body, every statement that neither declares nor registers a test, suite or benchmark.
    let mut ambient: HashMap<Option<NodeId>, Vec<NodeId>> = HashMap::new();
    for site in found.sites.iter().filter(|site| {
        !admitted.contains(&site.node)
            && matches!(
                site.kind,
                SiteKind::Registers(Registers::Hook(_)) | SiteKind::Wrapper(_)
            )
    }) {
        let Some(suites) = normalizer.suites_around(site.node) else {
            continue;
        };
        let scope = suites.last().copied();
        if let Some(statement) = normalizer.statement_in(site.node, scope) {
            ambient.entry(scope).or_default().push(statement);
        }
    }
    for &suite in structure.suites.keys() {
        for statement in normalizer.body_statements(suite) {
            if !inert(&normalizer, tree, statement) && !registration(statement) {
                ambient.entry(Some(suite)).or_default().push(statement);
            }
        }
    }
    let ambient_nodes = ambient.clone();
    let mut contexts: HashMap<Option<NodeId>, String> = HashMap::new();
    for (scope, mut statements) in ambient {
        statements.sort_by_key(|&statement| tree.span(statement).start);
        statements.dedup();
        let normal: Vec<String> = statements
            .into_iter()
            .map(|statement| normalizer.of(statement))
            .collect();
        contexts.insert(scope, normal.join(";"));
    }

    // What the file does while it loads, for comparison across files: top-level statements that
    // act without registering, and imports run for their effects alone.
    let mut module_context = String::new();
    for statement in tree.list(tree.root(), "body").into_iter().flatten() {
        // A mock Vitest does not hoist runs here, after the static imports, whichever binding
        // spells it: it is its canonical callee and arguments, apart from a hoisted `vi.mock`.
        if let Some(mock) = found
            .in_place_mocks
            .iter()
            .find(|mock| mock.statement == statement)
        {
            // The target is read from this file's directory, as a dynamic import's is.
            let arguments: Vec<String> = tree
                .list(mock.call, "arguments")
                .into_iter()
                .flatten()
                .enumerate()
                .map(|(index, argument)| {
                    let form = normalizer.of(argument);
                    match (index == 0)
                        .then(|| normalizer.importer_directory())
                        .flatten()
                    {
                        Some(directory) => format!("(from {directory:?} {form})"),
                        None => form,
                    }
                })
                .collect();
            module_context.push_str("inplace:");
            module_context.push_str(&mock.callee);
            module_context.push('(');
            module_context.push_str(&arguments.join(","));
            module_context.push_str(");");
            continue;
        }
        let kind = tree.kind(statement);
        let acts = !inert(&normalizer, tree, statement) && !registration(statement);
        let bare_import =
            kind == "ImportDeclaration" && tree.list(statement, "specifiers").is_empty();
        if acts || bare_import {
            module_context.push_str(&normalizer.of(statement));
            // What a bare import runs is the file it resolves to, not its spelling.
            if let Some(source) = tree
                .child(statement, "source")
                .and_then(|source| tree.text(source, "value"))
                .filter(|_| bare_import)
            {
                module_context.push_str(&run.sources.module_key(path, source, setting.root));
            }
            module_context.push(';');
        }
    }

    let table_site = |site: &Site| {
        site.chain.iter().any(|member| {
            matches!(
                setting.dialect.chain_member(member),
                Some(crate::framework::Chain::Table(_))
            )
        })
    };
    let suite_names: HashMap<NodeId, Option<String>> = found
        .sites
        .iter()
        .filter(|site| site.kind == SiteKind::Registers(Registers::Suite))
        .map(|site| {
            (
                site.node,
                if table_site(site) {
                    None
                } else {
                    runners::title(parsed, site.node, frame.as_ref())
                },
            )
        })
        .collect();
    // What each suite spells as its title, by its registering call: the segments of the suite
    // path a report names a participant by.
    let suite_titles: HashMap<NodeId, Option<String>> = found
        .sites
        .iter()
        .filter(|site| site.kind == SiteKind::Registers(Registers::Suite))
        .map(|site| (site.node, site.title.clone()))
        .collect();
    // A report location: the registering call, from its first byte, so a suppression comment
    // above the declaration applies to it.
    let at = |start: u32, end: u32| {
        let (start_line, start_column) = lines.position(source, start);
        let (end_line, end_column) = lines.position(source, end);
        Span {
            start: Position {
                line: start_line,
                column: start_column,
            },
            end: Position {
                line: end_line,
                column: end_column,
            },
            start_byte: start,
            end_byte: end,
        }
    };
    // A case as its site spells it, before anything keys it.
    let unkeyed = |site: &Site, exclusion: Option<Exclusion>| {
        unkeyed_case(
            at(site.span.start, site.span.end),
            runners::title(parsed, site.node, frame.as_ref()),
            exclusion,
        )
    };

    // Keep proven suite populations without constructing row values. Empty suites never register
    // their children; nonempty counts survive even when their frames cannot be materialized.
    let suite_populations: HashMap<NodeId, Option<usize>> = found
        .sites
        .iter()
        .filter(|site| site.kind == SiteKind::Registers(Registers::Suite))
        .filter_map(|site| {
            let callee = tree.child(site.node, "callee")?;
            let (modifiers, count) = normalizer.modifiers_with_row_limit(callee, site.member, 0);
            let rows = count.or_else(|| modifiers.rows.map(|rows| rows.len()));
            (rows.is_some() || table_site(site)).then_some((site.node, rows))
        })
        .collect();
    let suite_rows = |scope: &NodeId| suite_populations.get(structure.suites.get(scope)?).copied();
    // Inside a suite proved empty, or a loop proved never to iterate, nothing is registered: no
    // test, suite, benchmark or wrapper call.
    let registration_population = |normalizer: &mut Normalizer<'_>, node: NodeId| {
        if normalizer.suites_around(node).is_some_and(|scopes| {
            scopes
                .iter()
                .any(|scope| suite_rows(scope) == Some(Some(0)))
        }) {
            normal::Population::Known(0)
        } else {
            normalizer.population(node)
        }
    };

    // Comparison names take only a rendering the values establish; display may also cut long
    // values as the default limit does, which a project can change.
    let mut tests = Vec::new();
    let mut empty_tables = 0;
    let mut operand_proof = lang::operands::OperandProof::new(parsed, run.tables.operand_work_left);
    let mut completed_registrations = HashMap::new();
    // Suite registration provenance, by the registering call: the prefix a row finding may
    // anchor on is read from the record, not re-derived from the import's spelling.
    let suite_provenance: HashMap<NodeId, crate::inventory::Provenance> = found
        .sites
        .iter()
        .filter(|site| site.kind == SiteKind::Registers(Registers::Suite))
        .map(|site| (site.node, site.provenance))
        .collect();
    // A same-file helper's template registers through its admitted calls, which carry its cases.
    // A member Vitest 4's `bench` lacks (`each`, `for`, `concurrent`, ...) throws while the file
    // loads, so no benchmark in that file registers, whatever the call holds.
    let benchmarks = setting.benchmarks
        && found.sites.iter().all(|site| {
            site.kind != SiteKind::Registers(Registers::Bench)
                || setting.dialect.bench_chain_exists(&site.chain)
        });
    // A benchmark the file is known to run is read exactly as a test is, and marked.
    for site in found.sites.iter().filter(|site| {
        (site.kind == SiteKind::Registers(Registers::Test)
            || (benchmarks && site.kind == SiteKind::Registers(Registers::Bench)))
            && !expanded.templates.contains(&site.node)
    }) {
        let benchmark = site.kind == SiteKind::Registers(Registers::Bench);
        let base_population = registration_population(&mut normalizer, site.node);
        if base_population == normal::Population::Known(0) {
            continue;
        }
        // Inventory proved the call. Read modifiers from the selected bare test binding.
        let callee = tree.child(site.node, "callee").map(|callee| {
            if site.kind == SiteKind::Registers(Registers::Test) && site.chain.is_empty() {
                return tree
                    .literal_sequence_result(callee)
                    .filter(|&result| tree.kind(result) == "Identifier")
                    .unwrap_or(callee);
            }
            callee
        });
        let derived = frame.as_ref().and_then(|f| f.derived.get(&site.node));
        let child_count = match derived {
            Some(modifiers) => modifiers.rows.as_ref().map(Vec::len),
            None if table_site(site) => callee.and_then(|callee| {
                let (modifiers, count) =
                    normalizer.modifiers_with_row_limit(callee, site.member, 0);
                count.or_else(|| modifiers.rows.map(|rows| rows.len()))
            }),
            None => None,
        };
        if child_count == Some(0) {
            empty_tables += 1;
            continue;
        }
        // A known expansion must fit as a whole before its enclosing frames are built.
        let remaining_cases = MAX_TABLE_CASES_PER_FILE - run.tables.cases_used;
        let enclosing_scopes = normalizer.suites_around(site.node);
        // An unread population cannot establish that any case expansion was prevented.
        let enclosing_rows = enclosing_scopes.as_ref().and_then(|scopes| {
            scopes
                .iter()
                .filter_map(suite_rows)
                .try_fold(1usize, |count, rows| Some(count.saturating_mul(rows?)))
        });
        let known_cases = child_count.or_else(|| {
            (!table_site(site)
                && enclosing_scopes
                    .as_ref()
                    .is_some_and(|scopes| scopes.iter().any(|scope| suite_rows(scope).is_some())))
            .then_some(1)
        });
        let suite_frames = if child_count.is_some_and(|count| count > remaining_cases)
            || enclosing_rows.is_some_and(|parents| {
                known_cases.is_some_and(|rows| parents.saturating_mul(rows) > remaining_cases)
            })
            || (remaining_cases == 0
                && enclosing_rows.is_some_and(|rows| rows > 0)
                && enclosing_scopes
                    .as_ref()
                    .is_some_and(|scopes| scopes.iter().any(|scope| suite_rows(scope).is_some())))
        {
            vec![table_frames::Frame {
                proven: false,
                over_limit: true,
                ..table_frames::Frame::default()
            }]
        } else {
            table_frames::around(
                path,
                parsed,
                &structure,
                normal::Setting {
                    dialect: setting.dialect,
                    root: setting.root,
                    exports: &run.exports,
                    formatting: setting.formatting,
                },
                table_frames::Request {
                    node: site.node,
                    comparison_rows: 0,
                },
                &found,
                &mut run.tables,
            )
        };
        let frame_count = suite_frames.len();
        let mut site_capped = false;
        for (suite_ordinal, suite_frame) in suite_frames.into_iter().enumerate() {
            if site_capped {
                break;
            }
            let materialized = suite_frame.table && !suite_frame.rows.is_empty();
            let mut frame_normalizer;
            let (normalizer, module_normalizer) = if materialized {
                frame_normalizer = make_normalizer().for_suite_values(suite_frame.values.clone());
                (&mut frame_normalizer, Some(&normalizer))
            } else {
                (&mut normalizer, None)
            };
            let mut frame_contexts = HashMap::new();
            if materialized {
                for (scope, nodes) in &ambient_nodes {
                    #[cfg(test)]
                    {
                        run.tables.frame_contexts_normalized += 1;
                    }
                    let mut nodes = nodes.clone();
                    nodes.sort_by_key(|&n| tree.span(n).start);
                    nodes.dedup();
                    frame_contexts.insert(
                        *scope,
                        nodes
                            .into_iter()
                            .map(|n| normalizer.of(n))
                            .collect::<Vec<_>>()
                            .join(";"),
                    );
                }
            }
            let contexts = if materialized {
                &frame_contexts
            } else {
                &contexts
            };
            let mut frame_names;
            let suite_names = if materialized {
                frame_names = suite_names.clone();
                frame_names.extend(suite_frame.names.clone());
                &frame_names
            } else {
                &suite_names
            };
            let mut frame_titles;
            let suite_titles = if materialized {
                frame_titles = suite_titles.clone();
                frame_titles.extend(suite_frame.display.clone());
                &frame_titles
            } else {
                &suite_titles
            };
            let population = if materialized {
                normalizer.population(site.node)
            } else {
                base_population
            };
            if population == normal::Population::Known(0) {
                continue;
            }
            let mut record = unkeyed(site, None);
            // The title may read the enclosing suite rows' proved parameters, and a `let` the body
            // around its suite callbacks leaves.
            record.title = runners::title_in_suite(
                parsed,
                site.node,
                frame.as_ref(),
                &suite_frame.values,
                &deferral,
            );
            if let normal::Population::Known(iterations) = population {
                record.iterations = iterations;
            }
            record.benchmark = benchmark;
            record.suite_rows = suite_frame.rows.clone();
            // Display identity survives every refusal; it is not a name-comparison proof.
            let display_prefix = normalizer.suites_around(site.node).and_then(|scopes| {
                scopes
                    .iter()
                    .map(|scope| {
                        structure
                            .suites
                            .get(scope)
                            .and_then(|call| suite_titles.get(call))
                            .and_then(|title| title.clone())
                    })
                    .collect::<Option<Vec<_>>>()
            });
            let display_title = |title: &str| {
                let mut segments = display_prefix.clone()?;
                segments.push(title.to_owned());
                Some(segments.join(" > "))
            };
            record.full_title = record.title.as_deref().and_then(display_title);
            let remaining_cases = if suite_frame.over_limit {
                0
            } else {
                MAX_TABLE_CASES_PER_FILE - run.tables.cases_used
            };
            let (modifiers, rows_over_limit) = derived
                .cloned()
                .map(|modifiers| (modifiers, None))
                .or_else(|| {
                    callee.map(|callee| {
                        normalizer.modifiers_with_row_limit(callee, site.member, remaining_cases)
                    })
                })
                .unzip();
            let arguments: Vec<NodeId> = tree
                .list_entries(site.node, "arguments")
                .flatten()
                .collect();
            // A suite's `skip`/`todo` reaches every test declared inside it, table or not.
            let unmodified = normal::Modifiers::default();
            let activation = normalizer
                .activation(modifiers.as_ref().unwrap_or(&unmodified), &arguments)
                .within(
                    normalizer.enclosing_activation(site.node, |call| members.get(&call).copied()),
                );
            record.inert = activation.inert;
            // A callback-less todo remains outside the quality gate even when expansion stops.
            record.bodyless = modifiers.is_some()
                && normalizer.callback(site.node).is_none()
                && !arguments
                    .iter()
                    .any(|argument| tree.kind(*argument) == "SpreadElement");
            let table_rows = modifiers
                .as_ref()
                .and_then(|modifiers| modifiers.rows.as_ref());
            let expanded_suite_row = !suite_frame.rows.is_empty() && enclosing_rows.is_some();
            let table_cases = table_rows.map_or(usize::from(expanded_suite_row), Vec::len);
            let refused_rows = rows_over_limit.flatten();
            let child_rows = refused_rows
                .or_else(|| table_rows.map(Vec::len))
                .or_else(|| (!table_site(site)).then_some(1));
            let omitted_frames = suite_frame.over_limit.then_some(enclosing_rows).flatten();
            site_capped =
                suite_frame.over_limit || refused_rows.is_some() || table_cases > remaining_cases;
            if site_capped {
                record.exclusion = Some(Exclusion::TableCaseLimit);
                let frames = omitted_frames.unwrap_or(frame_count - suite_ordinal);
                record.table_instances = Some(
                    match child_rows.filter(|_| {
                        let complete = enclosing_rows.is_some()
                            && matches!(population, normal::Population::Known(_))
                            && normalizer.registration_is_unconditional(site.node)
                            && normalizer.registration_operands_complete(
                                site.node,
                                &mut operand_proof,
                                &mut completed_registrations,
                            );
                        run.tables.operand_work_left = if operand_proof.limited() {
                            0
                        } else {
                            operand_proof.remaining()
                        };
                        complete
                    }) {
                        Some(rows) => frames.saturating_mul(rows),
                        None => {
                            record.iterations = 1;
                            1
                        }
                    },
                );
            } else {
                run.tables.cases_used += table_cases;
            }
            let table_rows = table_rows.filter(|_| !site_capped);
            normalizer.take_unsupported_title();
            let row_titles = modifiers
                .as_ref()
                .filter(|_| !site_capped)
                .and_then(|m| {
                    m.rows.as_ref().map(|rows| {
                        rows.iter()
                            .map(|row| {
                                let render = |normalizer: &mut Normalizer<'_>, mode| {
                                    record.title.as_deref().and_then(|p| {
                                        normalizer.render_table_title(
                                            parsed,
                                            p,
                                            row,
                                            m.whole_rows,
                                            mode,
                                        )
                                    })
                                };
                                (
                                    row.index,
                                    (
                                        render(normalizer, crate::framework::TitleMode::Comparison),
                                        render(normalizer, crate::framework::TitleMode::Display),
                                        render(normalizer, crate::framework::TitleMode::Row),
                                    ),
                                )
                            })
                            .collect::<HashMap<_, _>>()
                    })
                })
                .unwrap_or_default();
            record.unsupported = suite_frame
                .unsupported
                .or(normalizer.take_unsupported_title());
            let display_test_row =
                |_: &str, row: &normal::TableRow, _| row_titles.get(&row.index)?.1.clone();
            let row_stride = table_rows
                .and_then(|rows| rows.iter().map(|r| r.index).max())
                .and_then(|n| n.checked_add(1))
                .unwrap_or(1);
            if suite_frame.table && !site_capped {
                record.runtime_row = suite_ordinal.checked_mul(row_stride);
            }
            // An excluded test is still one case per row of a table the file spells out.
            empty_tables += usize::from(table_rows.is_some_and(Vec::is_empty));
            // Name comparison consumes values, not display fallbacks. In particular an unread table
            // or a suite table cannot stand for its runtime names through a raw pattern. A
            // registration a function may run elsewhere has no name.
            let name_prefix: Option<Vec<String>> =
                normalizer.suites_around(site.node).and_then(|suites| {
                    suites
                        .iter()
                        .map(|scope| suite_names.get(structure.suites.get(scope)?)?.clone())
                        .collect()
                });
            let pattern = record.title.clone();
            // The one name a registration proves, for a compared test and for one refused only
            // for its callback alike.
            let comparison_name = |row: Option<&normal::TableRow>| -> Option<Vec<String>> {
                let mut segments = name_prefix.clone()?;
                let pattern = pattern.as_deref()?;
                segments.push(if table_site(site) {
                    row_titles.get(&row?.index)?.0.clone()?
                } else {
                    pattern.to_owned()
                });
                Some(segments)
            };
            let excluded = |exclusion: Exclusion| -> Vec<TestCase> {
                if site_capped {
                    let mut marker = record.clone();
                    if exclusion.reason().is_some() {
                        marker.exclusion = Some(exclusion);
                        if exclusion == Exclusion::UnprovedTableRow {
                            marker.table_instances = Some(1);
                            marker.iterations = 1;
                        }
                    }
                    return vec![marker];
                }
                let case = |row: Option<&normal::TableRow>| {
                    let rendered = row.and_then(|row| {
                        let pattern = record.title.as_deref()?;
                        let modifiers = modifiers.as_ref()?;
                        display_test_row(pattern, row, modifiers.whole_rows)
                    });
                    let mut case = record.clone();
                    case.row = row.map(|row| row.index);
                    case.runtime_row = record
                        .runtime_row
                        .and_then(|base| base.checked_add(row.map_or(0, |r| r.index)));
                    if let Some(title) = rendered.as_deref().and_then(display_title) {
                        case.full_title = Some(title);
                    }
                    if exclusion.keeps_name() {
                        case.name = comparison_name(row);
                    }
                    // Vitest marks a test with no callback `todo`, whatever its chain says.
                    case.inert |= exclusion == Exclusion::NoCallback;
                    case.exclusion = Some(exclusion);
                    case
                };
                match table_rows {
                    None => vec![case(None)],
                    Some(rows) => rows.iter().map(|row| case(Some(row))).collect(),
                }
            };
            let unread_callee = modifiers.is_none();
            if population == normal::Population::Unknown {
                tests.extend(excluded(Exclusion::UnprovedLoopPopulation));
                continue;
            }
            if (suite_frame.over_limit && enclosing_rows.is_none())
                || omitted_frames.is_some_and(|frames| frames > run.tables.frames_per_declaration)
                || suite_frame.table
                    && !suite_frame.over_limit
                    && (!suite_frame.proven || (!site_capped && record.runtime_row.is_none()))
            {
                tests.extend(excluded(Exclusion::UnprovedSuiteRow));
                continue;
            }
            if found.import_limit.is_some() {
                tests.extend(excluded(Exclusion::ImportLimit));
                continue;
            }
            if manifest_refused {
                tests.extend(excluded(Exclusion::UnreadableManifest));
                continue;
            }
            if found.direct_eval
                || found.non_hoisted_mock
                || found.unreadable_mock_factory
                || found.unreadable_fixture
            {
                tests.extend(excluded(if found.direct_eval {
                    Exclusion::DynamicBindings
                } else if found.non_hoisted_mock {
                    Exclusion::NonHoistedMock
                } else if found.unreadable_mock_factory {
                    Exclusion::UnreadableMockFactory
                } else {
                    Exclusion::UnreadableFixture
                }));
                continue;
            }
            let refused = expanded.refused.contains(&None)
                || normalizer.suites_around(site.node).is_some_and(|scopes| {
                    scopes
                        .iter()
                        .any(|scope| expanded.refused.contains(&Some(*scope)))
                });
            if refused {
                tests.extend(excluded(Exclusion::UnprovedRunner));
                continue;
            }
            let (Some(modifiers), Some(callback)) =
                (modifiers.as_ref(), normalizer.callback(site.node))
            else {
                // A spread may expand to the callback Vitest runs; only a test with none is a todo.
                let hidden = unread_callee
                    || arguments
                        .iter()
                        .any(|argument| tree.kind(*argument) == "SpreadElement");
                tests.extend(excluded(if hidden {
                    Exclusion::UnreadableCallback
                } else {
                    Exclusion::NoCallback
                }));
                continue;
            };
            if record.title.is_none() && !site_capped {
                tests.extend(excluded(Exclusion::UnresolvedTitle));
                continue;
            }
            if !callback.inline {
                tests.extend(excluded(Exclusion::NamedCallback));
                continue;
            }
            let (body, function) = (callback.argument, callback.function);
            if benchmark
                && arguments.iter().skip(1).any(|&argument| {
                    let inner = tree.inner(argument);
                    inner != tree.inner(body) && !plain_options(tree, inner)
                })
            {
                tests.extend(excluded(Exclusion::Benchmark));
                continue;
            }
            // Read parameter/receiver facts only on the capped tagged path or when binding rows.
            let parameters = || {
                let parameters: Option<Vec<NodeId>> = callback.inline.then(|| {
                    function
                        .map(|function| {
                            tree.list(function, "params")
                                .into_iter()
                                .flatten()
                                .collect()
                        })
                        .unwrap_or_default()
                });
                let observes_input = function.is_some_and(|function| {
                    let binds_receiver = tree.kind(function) != "ArrowFunctionExpression";
                    let guard_inputs =
                        modifiers.tagged_fields || (binds_receiver && modifiers.rows.is_some());
                    guard_inputs
                        && tree.child(function, "body").is_some_and(|body| {
                            crate::lang::uses_receiver(tree, &parsed.scopes, body)
                        })
                });
                parameters.filter(|_| !observes_input)
            };
            if site_capped
                && modifiers.tagged_fields
                && parameters().as_deref().is_none_or(|params| {
                    !normalizer.accepts_tagged_parameters(params, &modifiers.tagged_headers)
                })
            {
                tests.extend(excluded(Exclusion::UnprovedTableRow));
                continue;
            }
            let empty = function.is_some_and(|function| {
                tree.child(function, "body").is_some_and(|body| {
                    tree.kind(body) == "BlockStatement" && tree.list(body, "body").is_empty()
                })
            });
            if empty {
                tests.extend(excluded(Exclusion::EmptyBody));
                continue;
            }
            let Some(suites) = normalizer.suites_around(site.node) else {
                tests.extend(excluded(Exclusion::RegisteredInsideFunction));
                continue;
            };
            if function.is_some_and(|function| normalizer.order_dependent(function, !benchmark)) {
                tests.extend(excluded(Exclusion::OrderDependentState));
                continue;
            }
            let mut context = contexts.get(&None).cloned().unwrap_or_default();
            if suite_frame.isolated {
                context.push_str(&format!(
                    "|suite-input:{}:{:?}",
                    path.display(),
                    suite_frame.rows
                ));
            }
            let mut suite_expects_failure = false;
            let mut repeat_count = normal::RepeatCount::ProjectDefault;
            // A suite's options that may make it an expected failure without spelling it.
            let mut suite_outcome_unknown = false;
            for scope in &suites {
                // An enclosing suite's run condition, table or expected failure applies to the test
                // as well. How deep the suites nest changes nothing; only what each one adds does.
                if let Some(suite_callee) = structure
                    .suites
                    .get(scope)
                    .and_then(|call| tree.child(*call, "callee"))
                {
                    let call = structure.suites[scope];
                    let suite = normalizer
                        .modifiers_without_row_values(suite_callee, members.get(&call).copied());
                    let suite_arguments: Vec<NodeId> =
                        tree.list(call, "arguments").into_iter().flatten().collect();
                    let suite_body = suite_arguments
                        .iter()
                        .copied()
                        .find(|&argument| tree.inner(argument) == *scope)
                        .unwrap_or(*scope);
                    let (suite_options, suite_expected) =
                        normalizer.options(&suite_arguments, suite_body, &mut repeat_count);
                    let fails = suite.fails || suite_expected == normal::Expected::Failure;
                    suite_expects_failure |= fails;
                    suite_outcome_unknown |= suite_expected == normal::Expected::Unknown;
                    if suite.chain.contains('.') || fails || !suite_options.is_empty() {
                        context.push('|');
                        context.push_str(&suite.chain);
                        if fails {
                            context.push_str(".!fails");
                        }
                        context.push_str(&suite_options.join(","));
                    }
                }
                if let Some(statements) = contexts.get(&Some(*scope)) {
                    context.push('|');
                    context.push_str(statements);
                }
            }
            let (options, expected) = normalizer.options(&arguments, body, &mut repeat_count);
            let may_skip = activation.may_skip;
            match repeat_count {
                normal::RepeatCount::ProjectDefault => {}
                normal::RepeatCount::Fixed(count) => {
                    context.push_str(&format!("|repeat-count:{count}"))
                }
                normal::RepeatCount::Unknown => {
                    tests.extend(excluded(Exclusion::UnprovedRepeatCount));
                    continue;
                }
            }
            let fails = if modifiers.fails || expected == normal::Expected::Failure {
                ".!fails"
            } else {
                ""
            };
            // A larger passing test proves a smaller one's events only when both expect to pass,
            // which options that cannot be read (`{ fails: flag }`, `{ ...o }`) do not establish.
            let expects_failure = suite_expects_failure
                || !fails.is_empty()
                || suite_outcome_unknown
                || expected == normal::Expected::Unknown;
            let options = options.join(",");
            // A row of a table the file spells out is the callback with its parameters bound to the
            // row's cells, so it compares with a test that spells those values itself.
            // Only an inline callback's parameters are bound: a named one may run elsewhere.
            if site_capped {
                tests.push(record);
                break;
            }
            let parameters = parameters();
            let rows = match &modifiers.rows {
                None => vec![(HashMap::new(), false, String::new())],
                Some(rows) => rows
                    .iter()
                    .map(|row| {
                        match parameters
                            .as_deref()
                            .and_then(|parameters| normalizer.bind_row(parameters, &row.value))
                        {
                            Some((bound, every)) => (bound, every, String::new()),
                            None => {
                                let cells: Vec<NodeId> = match &row.value {
                                    normal::Row::Spread(cells) => cells.clone(),
                                    normal::Row::Whole(row, _) => vec![*row],
                                    normal::Row::Fields(fields) => {
                                        fields.iter().map(|(_, node)| *node).collect()
                                    }
                                };
                                let written: Vec<String> = match &row.value {
                                    normal::Row::Fields(fields) => fields
                                        .iter()
                                        .map(|(name, node)| {
                                            format!("{name:?}:{}", normalizer.of(*node))
                                        })
                                        .collect(),
                                    _ => {
                                        cells.into_iter().map(|cell| normalizer.of(cell)).collect()
                                    }
                                };
                                (HashMap::new(), false, written.join(","))
                            }
                        }
                    })
                    .collect(),
            };
            let table = modifiers.rows.is_some();
            let row_prefix_known = suites.iter().all(|scope| {
                structure.suites.get(scope).is_some_and(|&call| {
                    suite_provenance.get(&call).is_some_and(|&provenance| {
                        normal::row_identity::suite_prefix_known(parsed, call, provenance)
                    })
                })
            });
            // Each row's body, rendered flat and traced. An incomplete trace says nothing about the
            // flat form, so it excludes nothing here: only a rule reading traces skips the row. A flat
            // form past the depth bound can match nothing, so its test is excluded out loud.
            // Reachability uses the module's tree and scopes, independent of suite-row values.
            let parameterization_uncertain = module_normalizer
                .unwrap_or(normalizer)
                .parameterization_uncertain(body);
            // A fully bound table row compares with the same test written out directly.
            let chain_for = |every| {
                if table && every {
                    &modifiers.untabled
                } else {
                    &modifiers.chain
                }
            };
            let row_keys: Option<Vec<[u64; 3]>> = rows
                .iter()
                .map(|(bound, every, unbound)| {
                    normalizer.take_truncated();
                    let rendered = normalizer.substituted(body, bound.clone(), *every);
                    if normalizer.take_truncated() {
                        return None;
                    }
                    let chain = chain_for(*every);
                    let key = format!(
                        "{chain}{fails}\u{1}{options}\u{1}{unbound}\u{1}{rendered}\u{1}{context}"
                    );
                    Some([
                        digest(&key),
                        digest(&format!("{key}\u{1}{module_context}")),
                        digest(&rendered),
                    ])
                })
                .collect();
            let Some(row_keys) = row_keys else {
                tests.extend(excluded(Exclusion::TruncatedBody));
                continue;
            };
            // The trace walks the function itself, not the argument as written: a parenthesized or
            // type-wrapped callback would otherwise read as a body with no statements in it.
            let traced_body = function.unwrap_or(body);
            let retain_tests = frame.as_ref().is_none_or(|frame| !frame.diagnostic_only);
            let emit_views = retain_tests && run.diagnostics;
            for (index, ((bound, every, unbound), [key, module_key, body_digest])) in
                rows.iter().zip(row_keys).enumerate()
            {
                let exclusion = modifiers.rows.as_ref().and_then(|rows| {
                    (matches!(rows[index].value, normal::Row::Fields(_)) && !unbound.is_empty())
                        .then_some(Exclusion::UnprovedTableRow)
                });
                let traced = if retain_tests && (exclusion.is_none() || emit_views) {
                    let work = if exclusion.is_none() {
                        &mut run.binding_work
                    } else {
                        &mut run.diagnostic_binding_work
                    };
                    crate::behavior::trace_within(
                        normalizer,
                        parsed,
                        traced_body,
                        bound.clone(),
                        *every,
                        work,
                    )
                } else {
                    Ok((
                        crate::behavior::Trace::default(),
                        normalizer.callback_form(traced_body),
                    ))
                };
                let binding_limited = traced.is_err() && exclusion.is_none();
                let (trace, callback_form) =
                    traced.unwrap_or_else(|form| (crate::behavior::Trace::default(), form));
                let name =
                    comparison_name(modifiers.rows.as_ref().and_then(|rows| rows.get(index)));
                let full_title = table_site(site)
                    .then(|| {
                        let row = modifiers.rows.as_ref()?.get(index)?;
                        display_test_row(pattern.as_deref()?, row, modifiers.whole_rows)
                    })
                    .flatten()
                    .and_then(|title| display_title(&title))
                    .or_else(|| record.full_title.clone());
                let row_class = (|| {
                    if !row_prefix_known {
                        return None;
                    }
                    let row = modifiers.rows.as_ref()?.get(index)?;
                    let identity =
                        normal::row_identity::identity(normalizer, &row.value, function?)?;
                    let rendered = row_titles.get(&row.index)?.2.clone()?;
                    if name.as_ref()?.last()? != &rendered {
                        return None;
                    }
                    Some(digest(&identity))
                })();
                let chain = chain_for(*every);
                let form = callback_form.token();
                let parameterization_eligible =
                    trace.complete && !parameterization_uncertain && trace.ordinary_events != 0;
                let shape = (parameterization_eligible || emit_views).then(|| {
                    let bound = modifiers
                        .rows
                        .as_ref()
                        .and_then(|rows| rows.get(index))
                        .and_then(|row| {
                            normalizer.bind_row_shape(parameters.as_deref()?, &row.value)
                        })
                        .map(|(bound, _)| bound)
                        .unwrap_or_default();
                    normalizer.take_truncated();
                    let shape = normalizer.shape(body, bound, *every);
                    let complete = !normalizer.take_truncated();
                    (shape, complete)
                });
                let parameterization_key = parameterization_eligible.then(|| {
                    let shape = &shape.as_ref().expect("eligible shape was rendered").0;
                    digest(&format!(
                        "{chain}{fails}\u{1}{options}\u{1}{unbound}\u{1}{shape}\u{1}{context}"
                    ))
                });
                let views = emit_views.then(|| {
                    let (shape, complete) = shape.as_ref().expect("diagnostic shape was rendered");
                    Box::new(records::Views {
                        body: body_digest,
                        shape: complete.then(|| digest(shape)),
                        trace: trace
                            .complete
                            .then(|| digest(&format!("{:?}", trace.events))),
                        context: digest(&format!("{context}\u{1}{module_context}")),
                        modifiers: digest(&format!("{chain}{fails}\u{1}{options}\u{1}{unbound}")),
                    })
                });
                tests.push(TestCase {
                    runtime_row: record.runtime_row.and_then(|base| {
                        base.checked_add(
                            modifiers.rows.as_ref().map_or(0, |rows| rows[index].index),
                        )
                    }),
                    views,
                    row: modifiers.rows.as_ref().map(|rows| rows[index].index),
                    row_class,
                    key,
                    module_key,
                    body: body_digest,
                    parameterization_key,
                    trace: trace.events,
                    ordinary_events: trace.ordinary_events,
                    trace_complete: trace.complete,
                    binding_limited,
                    similarity_key: digest(&format!(
                        "{chain}{fails}\u{1}{options}\u{1}{unbound}\u{1}{context}\u{1}{form}"
                    )),
                    subsumption_key: (!expects_failure
                        && !(setting.dialect.placeholder)(&parsed.tree, traced_body)
                        && (!table_site(site) || modifiers.rows.is_some()))
                    .then(|| digest(&format!("{chain}\u{1}{unbound}\u{1}{context}\u{1}{form}"))),
                    callback_form,
                    name,
                    full_title,
                    inert: record.inert,
                    may_skip,
                    exclusion,
                    ..record.clone()
                });
            }
        }
    }

    // What a wrapper call, a module load or an escaped registration function registers is spelled
    // in another module: one excluded case per site, since how many tests it is is not known.
    let wrappers: Vec<_> = found
        .sites
        .iter()
        .filter(|site| {
            site.kind == SiteKind::Wrapper(Reach::Tasks)
                && !admitted.contains(&site.node)
                && !expanded.templates.contains(&site.node)
                && registration_population(&mut normalizer, site.node)
                    != normal::Population::Known(0)
        })
        .map(|site| site.position)
        .collect();
    let elsewhere = wrappers
        .into_iter()
        .chain(found.loads.iter().copied())
        .chain(found.escapes.iter().map(|escape| escape.offset));
    for start in elsewhere {
        tests.push(unkeyed_case(
            at(start, start),
            None,
            Some(Exclusion::RegisteredElsewhere),
        ));
    }
    // A benchmark the file is not known to run is counted, one excluded case each.
    for site in found
        .sites
        .iter()
        .filter(|site| !benchmarks && site.kind == SiteKind::Registers(Registers::Bench))
    {
        if registration_population(&mut normalizer, site.node) == normal::Population::Known(0) {
            continue;
        }
        tests.push(unkeyed(site, Some(Exclusion::Benchmark)));
    }

    let mut sites: Vec<SiteRecord> = found
        .loads
        .iter()
        .map(|&start| {
            let (line, column) = lines.position(source, start);
            SiteRecord {
                kind: "module-load",
                line,
                line_from: line,
                column,
                chain: String::new(),
            }
        })
        .collect();
    sites.extend(found.sites.iter().map(|site| {
        let (line, column) = lines.position(source, site.position);
        SiteRecord {
            kind: site_kind(setting.dialect, site.kind),
            line,
            line_from: lines.line(site.from),
            column,
            chain: site.chain.join("."),
        }
    }));
    // A suite table whose rows normalization proved empty registers nothing, like a test table;
    // every other suite declaration is a container.
    let mut containers = 0;
    for site in found
        .sites
        .iter()
        .filter(|site| site.kind == SiteKind::Registers(Registers::Suite))
    {
        if registration_population(&mut normalizer, site.node) == normal::Population::Known(0) {
            continue;
        }
        let empty = tree
            .child(site.node, "callee")
            .and_then(|callee| {
                normalizer
                    .modifiers_without_row_values(callee, site.member)
                    .rows
            })
            .is_some_and(|rows| rows.is_empty());
        if empty {
            empty_tables += 1;
        } else {
            containers += 1;
        }
    }
    let mut suites = suites::collect(
        parsed,
        &found,
        &structure,
        &contexts,
        &tests,
        &mut normalizer,
        (setting, source),
    );
    let (suite_rows, suite_rows_refused) = if setting.compare_suite_rows {
        suites::table_rows(
            path,
            parsed,
            &found,
            &structure,
            &tests,
            (
                normal::Setting {
                    dialect: setting.dialect,
                    root: setting.root,
                    exports: &run.exports,
                    formatting: setting.formatting,
                },
                source,
            ),
            &mut run.tables,
        )
    } else {
        (Vec::new(), false)
    };
    suites.extend(suite_rows);
    let mut helper_sources = BTreeMap::new();
    let mut imported_hooks = Vec::new();
    let scheduling_safe = expanded.calls.iter().all(|call| call.scheduling_safe);
    let mut imported_diagnostic_hooks = Vec::new();
    let imported_tests: Vec<_> = expanded
        .calls
        .iter()
        .filter(|expansion| expansion.tests.iter().any(TestCase::witnesses_hooks))
        .map(|expansion| expansion.call)
        .collect();
    let admitted_calls: Vec<_> = expanded
        .calls
        .iter()
        .map(|expansion| expansion.call)
        .collect();
    for expansion in expanded.calls {
        let mut expansion_tests = expansion.tests;
        // A call inside the caller's suites registers into them: its cases take the caller's
        // suite chain exactly as an ordinary test written in the same body would, so an
        // expanded case and a hand-written twin in one suite key together. Such a call registers
        // no hooks (`closed_batch` refuses one that would).
        let scopes = normalizer.suites_around(expansion.call).unwrap_or_default();
        if !scopes.is_empty() {
            let names: Option<Vec<String>> = scopes
                .iter()
                .map(|scope| {
                    structure
                        .suites
                        .get(scope)
                        .and_then(|call| suite_names.get(call))
                        .and_then(|name| name.clone())
                })
                .collect();
            let displays: Option<Vec<String>> = scopes
                .iter()
                .map(|scope| {
                    structure
                        .suites
                        .get(scope)
                        .and_then(|call| suite_titles.get(call))
                        .and_then(|title| title.clone())
                })
                .collect();
            // The comparison name and the display title are proved apart: a `const` title renders
            // as a name with no literal display. A name with an unproved prefix has none.
            for test in &mut expansion_tests {
                test.name = match (&names, test.name.take()) {
                    (Some(names), Some(mut segments)) => {
                        let mut prefixed = names.clone();
                        prefixed.append(&mut segments);
                        Some(prefixed)
                    }
                    _ => None,
                };
                if let (Some(displays), Some(title)) = (&displays, &test.full_title) {
                    let mut segments = displays.clone();
                    segments.push(title.clone());
                    test.full_title = Some(segments.join(" > "));
                }
            }
        }
        tests.extend(expansion_tests);
        helper_sources.extend(expansion.sources);
        imported_hooks.extend(expansion.hooks);
        imported_diagnostic_hooks.extend(expansion.diagnostic_hooks);
    }
    let imported_context = lifecycle_context(&imported_hooks);
    if !imported_context.is_empty() {
        contextualize_imported_tests(&mut tests, &imported_context);
    }
    let hooks = hooks::collect(
        parsed,
        &found,
        &structure,
        &tests,
        &mut normalizer,
        (setting.dialect, source),
        (
            &imported_hooks,
            &imported_tests,
            &admitted_calls,
            scheduling_safe,
        ),
    );
    for (path, diagnostic) in &mut imported_diagnostic_hooks {
        diagnostic.effect_key = hooks
            .declarations
            .iter()
            .enumerate()
            .find_map(|(index, hook)| {
                (hook.path.as_ref() == Some(path)
                    && hook.span == diagnostic.span
                    && hooks.chains.iter().any(|chain| chain.contains(&index)))
                .then(|| hook.key.as_deref().map(digest))
                .flatten()
            });
    }
    let diagnostic_hooks = if run.diagnostics {
        records::hooks(
            parsed,
            &found,
            &hooks,
            &mut normalizer,
            setting.dialect,
            (source, &lines),
            &mut run.diagnostic_binding_work,
        )
    } else {
        Vec::new()
    };
    let diagnostic_path = run.sources.relative(path, setting.root).unwrap_or_else(|| {
        path.strip_prefix(setting.root)
            .unwrap_or(path)
            .to_path_buf()
    });
    Ok(FileCorpus {
        diagnostic_hooks: diagnostic_hooks
            .into_iter()
            .map(|hook| (diagnostic_path.clone(), hook))
            .chain(imported_diagnostic_hooks)
            .collect(),
        import_limit: found.import_limit.clone(),
        context_refusals: [
            suite_rows_refused.then_some(Exclusion::TableCaseLimit),
            found
                .import_limit
                .is_some()
                .then_some(Exclusion::ImportLimit),
            found.direct_eval.then_some(Exclusion::DynamicBindings),
            // Taken once per file, after every module its reading followed.
            (frame.is_none() && inventory::take_unread_imports())
                .then_some(Exclusion::UnreadableImport),
            (frame.is_none() && found.multiple_conditional_loads).then_some(
                if found.conditional_provider_limit {
                    Exclusion::ConditionalProviderLimit
                } else {
                    Exclusion::MultipleConditionalLoads
                },
            ),
            // A refused manifest leaves the read partial, whether the inventory or a later
            // resolution needed it, and whether or not the file has a test to leave out.
            (frame.is_none() && (lang::take_manifest_refusal() || manifest_refused))
                .then_some(Exclusion::UnreadableManifest),
            found.non_hoisted_mock.then_some(Exclusion::NonHoistedMock),
            found
                .unreadable_mock_factory
                .then_some(Exclusion::UnreadableMockFactory),
            found
                .unreadable_fixture
                .then_some(Exclusion::UnreadableFixture),
        ]
        .into_iter()
        .flatten()
        .collect(),
        helper_sources: helper_sources.into_iter().collect(),
        hooks,
        suites,
        tests,
        sites,
        empty_tables,
        containers,
        parse_errors: parsed.parse_errors,
    })
}

/// Context surrounding imported registrations belongs to their executions, even though their
/// declarations were normalized in another module.
fn lifecycle_context(imported: &[runners::ImportedHook]) -> String {
    let context: Vec<_> = imported
        .iter()
        .map(|imported| {
            format!(
                "{:?}\u{1}{}",
                imported.hook.timing,
                imported.hook.key.as_deref().unwrap_or("unknown")
            )
        })
        .collect();
    context.join("\u{1}")
}

/// Prevent tests under an imported lifecycle from borrowing equivalence across another caller.
fn contextualize_imported_tests(tests: &mut [TestCase], context: &str) {
    let contextualize = |key: u64| digest(&format!("{key}\u{1}{context}"));
    for test in tests {
        test.key = contextualize(test.key);
        test.module_key = contextualize(test.module_key);
        test.parameterization_key = test.parameterization_key.map(contextualize);
        test.similarity_key = contextualize(test.similarity_key);
        test.subsumption_key = test.subsumption_key.map(contextualize);
        if let Some(views) = &mut test.views {
            views.context = contextualize(views.context);
        }
    }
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

impl Engine {
    /// Skipped row proofs remain read uncertainty as well as table allowance exhaustion.
    pub fn record_read_causes(&self, causes: &mut crate::model::IncompleteCauses) {
        causes.unresolved_contexts = self.unresolved;
        causes.table_expansion_exhausted = self.table_expansion_exhausted;
    }

    /// An engine whose imports and resolver metadata come from one explicit source view.
    pub fn with_sources(sources: lang::Sources) -> Self {
        Self {
            run: Run::with_sources(sources),
            ..Self::default()
        }
    }

    /// Reads one test file at `path` (`relative` to the root): its exclusion entry, if it has one,
    /// and whether the file was read only in part. `further` holds reasons the shell found before
    /// the read (an undetermined `globals`), listed after the engine's own.
    pub fn read(
        &mut self,
        path: &Path,
        relative: &Path,
        source: &str,
        setting: Setting,
        keep_sites: bool,
        further: Vec<(ExclusionReason, String)>,
    ) -> (Option<ExcludedFile>, bool) {
        let read = self.read_with_sources(path, relative, source, setting, keep_sites, further);
        (read.excluded_file, read.partial)
    }

    /// Read with exact helper snapshots for source directives and source-aware reporters.
    /// Snapshots remain transient unless the shell explicitly retains them for a report.
    pub fn read_with_sources(
        &mut self,
        path: &Path,
        relative: &Path,
        source: &str,
        setting: Setting,
        keep_sites: bool,
        further: Vec<(ExclusionReason, String)>,
    ) -> FileRead {
        self.read_with_admission(path, relative, source, setting, keep_sites, further)
            .0
    }

    /// Read helper snapshots and report whether extraction admitted the source, including a partial read.
    pub fn read_with_admission(
        &mut self,
        path: &Path,
        relative: &Path,
        source: &str,
        setting: Setting,
        keep_sites: bool,
        further: Vec<(ExclusionReason, String)>,
    ) -> (FileRead, bool) {
        // On a stack sized for the parser: [`crate::lang::limits`].
        self.run.diagnostics = keep_sites;
        let run = &mut self.run;
        let confined = std::sync::atomic::AtomicBool::new(false);
        let confined_flag = &confined;
        let mut read = std::thread::scope(|scope| {
            std::thread::Builder::new()
                .name("vitest-dedup-corpus".to_owned())
                .stack_size(crate::lang::limits::EXTRACTION_STACK_BYTES)
                .spawn_scoped(scope, move || {
                    // A tsconfig-confined resolution leaves the root through the project's own
                    // configuration; the read is partial.
                    let corpus = file(path, source, setting, run);
                    confined_flag.store(
                        crate::lang::take_confinement_refusal(),
                        std::sync::atomic::Ordering::Relaxed,
                    );
                    corpus
                })
                .map_err(|error| Failure::Start(error.to_string()))?
                .join()
                .map_err(|_| Failure::Panicked)
        });
        let confined = confined.load(std::sync::atomic::Ordering::Relaxed);
        let source_admitted = matches!(&read, Ok(Ok(_)));
        let helper_sources = match &mut read {
            Ok(Ok(corpus)) => std::mem::take(&mut corpus.helper_sources),
            _ => Vec::new(),
        };
        // A budget refusal is named by the bound it hit.
        let limit = matches!(read, Ok(Err(Refusal::SourceLimit)))
            .then(|| crate::lang::limits::parse_refusal(source))
            .flatten();
        let (excluded_file, partial) =
            self.record(relative, read, keep_sites, further, confined, limit);
        let partial = partial || confined;
        (
            FileRead {
                excluded_file,
                partial,
                helper_sources,
            },
            source_admitted,
        )
    }

    /// Adds what reading the file at `relative` gave, or why it did not run, with the shell's
    /// `further` reasons: its exclusion entry, if it has one, and whether it was read only in
    /// part.
    fn record(
        &mut self,
        relative: &Path,
        read: Result<Result<FileCorpus, Refusal>, Failure>,
        keep_sites: bool,
        further: Vec<(ExclusionReason, String)>,
        confined: bool,
        limit: Option<String>,
    ) -> (Option<ExcludedFile>, bool) {
        let unparsed = |reason, detail: String| {
            let mut reasons = vec![(reason, detail)];
            reasons.extend(further.iter().cloned());
            let entry = exclusions::counted_file(relative.to_path_buf(), reasons, 0, 0);
            (entry, true)
        };
        let corpus = match read {
            Ok(Ok(corpus)) => corpus,
            Ok(Err(refusal)) => {
                return match refusal {
                    Refusal::UnsupportedSource => unparsed(
                        ExclusionReason::UnsupportedSource,
                        "the file's extension is not a JavaScript or TypeScript source type"
                            .to_owned(),
                    ),
                    Refusal::Fatal => unparsed(
                        ExclusionReason::ParseError,
                        "the file could not be parsed".to_owned(),
                    ),
                    // The parser refuses only what `parse_refusal` names, so the text is there.
                    Refusal::SourceLimit => {
                        unparsed(ExclusionReason::SourceLimit, limit.unwrap_or_default())
                    }
                };
            }
            // Nothing ran, so the caches are as the previous file left them.
            Err(Failure::Start(error)) => {
                return unparsed(
                    ExclusionReason::ExtractionFailed,
                    format!("could not start the bounded analysis thread: {error}"),
                );
            }
            Err(Failure::Panicked) => {
                // A panic may have left the caches half-written. Keys do not depend on what was
                // read before, so the files after this one key the same from empty caches.
                self.run.clear();
                return unparsed(
                    ExclusionReason::ExtractionFailed,
                    "the file could not be read: the analysis failed and was recovered".to_owned(),
                );
            }
        };
        self.empty_tables += corpus.empty_tables;
        self.containers += corpus.containers;
        if corpus
            .tests
            .iter()
            .any(|case| case.table_instances.is_some())
        {
            self.table_expansion_exhausted = true;
        }
        let mut reasons: Vec<(ExclusionReason, String)> = Vec::new();
        let mut context_partial = false;
        for refusal in &corpus.context_refusals {
            if *refusal == Exclusion::TableCaseLimit {
                self.table_expansion_exhausted = true;
            } else {
                context_partial = true;
            }
            if let Some((reason, detail)) = refusal.reason() {
                let detail = if *refusal == Exclusion::ImportLimit {
                    corpus
                        .import_limit
                        .as_ref()
                        .map_or_else(|| detail.to_owned(), ImportLimit::detail)
                } else {
                    detail.to_owned()
                };
                reasons.push((reason, detail));
            }
        }
        if corpus.parse_errors > 0 {
            reasons.push((
                ExclusionReason::ParseError,
                "the parser reported errors; the file was read as far as it parsed".to_owned(),
            ));
        }
        let mut unresolved = 0;
        let mut nothing_to_compare = 0;
        for (exclusion, count) in corpus.exclusions() {
            if let Some((reason, detail)) = exclusion.reason() {
                unresolved += count;
                reasons.push((reason, detail.to_owned()));
            } else {
                nothing_to_compare += count;
            }
        }
        // A file's own refusals, before the shell's reasons (an undetermined `globals` is no part of
        // why a file has nothing to compare).
        if corpus.tests.is_empty()
            && corpus.containers == 0
            && reasons.is_empty()
            && corpus.empty_tables > 0
        {
            let path = relative.to_path_buf();
            self.retained.blind = self.retained.blind.saturating_add(path.heap_bytes());
            self.proven_empty.push(path);
        }
        reasons.extend(further);
        // Named so a comparable file read under a configuration that reaches past the root is
        // visible, not an unattributed partial count.
        if confined {
            reasons.push((
                ExclusionReason::ImportOutsideRoot,
                "an import resolved outside the analysis root through the tsconfig and was not read"
                    .to_owned(),
            ));
        }
        // Last, so it never outranks a cause that excludes a test, and not counted: only the rules
        // that read a trace leave the case out.
        if corpus
            .tests
            .iter()
            .any(|test| test.exclusion.is_none() && !test.trace_complete)
        {
            reasons.push((
                ExclusionReason::IncompleteTrace,
                "a test's behavior was not read to the end, so near-duplicate-test, subsumed-test and \
                 parameterization-candidate do not compare it"
                    .to_owned(),
            ));
        }
        use crate::memory::HeapBytes;
        let case_count = corpus.tests.len();
        self.eligible = corpus
            .tests
            .iter()
            .filter(|case| case.gate_eligible())
            .map(|case| {
                case.table_instances
                    .unwrap_or(1)
                    .saturating_mul(case.iterations as usize)
            })
            .fold(self.eligible, usize::saturating_add);
        let mut corpus = corpus;
        let cases = (relative.to_path_buf(), std::mem::take(&mut corpus.tests));
        self.retained.cases = self.retained.cases.saturating_add(cases.heap_bytes());
        self.files.push(cases);
        let suites = (relative.to_path_buf(), std::mem::take(&mut corpus.suites));
        self.retained.suites = self.retained.suites.saturating_add(suites.heap_bytes());
        self.suites.push(suites);
        let hooks = (relative.to_path_buf(), std::mem::take(&mut corpus.hooks));
        self.retained.hooks = self.retained.hooks.saturating_add(hooks.heap_bytes());
        self.hooks.push(hooks);
        for hook in corpus.diagnostic_hooks {
            self.retained.hooks = self.retained.hooks.saturating_add(hook.heap_bytes());
            self.diagnostic_hooks.push(hook);
        }
        self.tests += case_count;
        self.unresolved += unresolved;
        if unresolved > 0 && unresolved + nothing_to_compare == case_count {
            let blind = BlindFile {
                path: relative.to_path_buf(),
                tests: unresolved,
            };
            self.retained.blind = self.retained.blind.saturating_add(blind.heap_bytes());
            self.blind.push(blind);
        }
        if keep_sites {
            for site in corpus.sites {
                let site = (relative.to_path_buf(), site);
                self.retained.sites = self.retained.sites.saturating_add(site.heap_bytes());
                self.sites.push(site);
            }
        }
        let entry =
            exclusions::counted_file(relative.to_path_buf(), reasons, unresolved, case_count);
        (entry, corpus.parse_errors > 0 || context_partial)
    }

    /// Files, by path relative to the root, whose only declarations are statically empty tables.
    pub fn proven_empty_files(&self) -> &[PathBuf] {
        &self.proven_empty
    }

    /// Blind files, ordered by decreasing unresolved count and then by path.
    pub fn blind_files(&self) -> Vec<BlindFile> {
        let mut blind = self.blind.clone();
        blind.sort_by(|a, b| a.rank().cmp(&b.rank()));
        blind
    }
}

#[cfg(test)]
mod tests;
