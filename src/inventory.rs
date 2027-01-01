//! Every registration site of a module, found by provenance, never by evaluation.
//!
//! A call is a site when its callee resolves to a registration function: an API export reached
//! through imports, namespaces, `const` aliases, values a fixture extension builds, the in-source
//! member or a free global (when the project enables globals); or a function whose body holds a
//! site (a wrapper), in this module or imported from another project module. `test.each(rows)('t',
//! fn)` is one site at the outer call. A registration function read as a value (`[test].forEach`,
//! `run(test)`) is an escape: what it registers there is not followed. Nothing is executed or
//! unrolled.
//!
//! API names are read from the [`Dialect`]; this module spells none.

mod exports;
mod imports;
mod loads;
mod module;
pub(crate) use module::lifecycle;
#[cfg(test)]
pub(crate) use module::{take_mock_bindings, take_mock_uses};
mod reach;
mod reading;
pub mod runners;
mod setup;
pub use exports::Export;
use module::runner_setup_access;
pub use reading::Input;
pub(crate) use setup::setup_access;

use crate::framework::{Dialect, Formatting, Registers};
use crate::lang::{NodeId, Parsed, Span};
use exports::{LoadEvents, ModuleExports};
use loads::{ConditionalLoad, MAX_TRACKED_PROVIDERS};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// What a site registers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SiteKind {
    /// A test, suite, benchmark or hook.
    Registers(Registers),
    /// A call of a wrapper, and what it may register.
    Wrapper(Reach),
}

/// What calling a wrapper may register.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Reach {
    /// Hooks only: every registration in its body is a hook or a call of a hooks-only wrapper.
    Hooks,
    /// A hook read under another name: it registers a hook, and the framework reads its arguments.
    Hook,
    /// Tests, suites or benchmarks, or what the inventory cannot tell.
    Tasks,
}

/// How the callee of a site reaches the API.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provenance {
    /// An import, a namespace member, the in-source member, an alias or a value derived from one.
    Direct,
    /// A name no scope declares, which the project's globals provide.
    Global,
    /// A wrapper, or a value a call handed a registration function returns.
    Wrapper,
    /// An exported framework registration value, rather than a user-defined runner body.
    Derived,
}

/// A lexical fact around a site.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Label {
    /// Inside a loop.
    Loop,
    /// Inside a branch.
    Conditional,
    /// Inside a `try`.
    Try,
    /// Inside the callback a registration receives.
    RegistrationBody,
    /// Inside a callback another call receives.
    Callback,
    /// Inside some other function.
    Function,
}

/// One registering call.
#[derive(Clone, Debug)]
pub struct Site {
    /// The call (or tagged template).
    pub node: NodeId,
    /// Its span.
    pub span: Span,
    /// What it registers.
    pub kind: SiteKind,
    /// The callee chain past the registration name: member names, `()` for a call.
    pub chain: Vec<String>,
    /// The member of a test function the callee registers through (`test.skip.describe`), when
    /// it is one: nothing chained before it applies to the call.
    pub member: Option<NodeId>,
    /// How the callee reaches the API.
    pub provenance: Provenance,
    /// The title, when the first argument is a string the source spells.
    pub title: Option<String>,
    /// Where V8 places the call, which is where Vitest places what it registers: the property of
    /// a member callee, the `(` of a call through a call or pure sequence, else the callee.
    pub position: u32,
    /// Where a transform's source map may place it instead: the callee's start for a call of a
    /// call, the selected identifier of a pure sequence, else [`Site::position`].
    pub from: u32,
    /// The lexical facts around it, innermost first.
    pub labels: Vec<Label>,
}

/// A registration value or call whose behavior cannot be proved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Escape {
    /// Where the value is read.
    pub offset: u32,
    /// The expression reading it, cut to 80 characters.
    pub text: String,
    /// The call node when the escape represents a registration site.
    pub registration: Option<NodeId>,
}

/// A module-top-level statement calling a mock member the framework does not hoist
/// (`tools.mock` for `vi as tools`): it changes module state where it is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InPlaceMock {
    /// The top-level statement.
    pub statement: NodeId,
    /// The call.
    pub call: NodeId,
    /// The member it calls on the canonical mocking namespace (`vi.mock`), whatever binding
    /// spells it.
    pub callee: String,
}

/// What one module registers.
#[derive(Clone, Debug, Default)]
pub struct Inventory {
    /// The file reaches distinct conditional registration providers and either no load records
    /// what at least one of them registers or provider tracking exceeded its limit, the project's
    /// configuration admits the namespace route, and the file calls no mocking member Vitest
    /// hoists above its imports: whether a mocked import still evaluates the module it names is
    /// not read.
    pub multiple_conditional_loads: bool,
    /// Provider tracking overflow was the cause of the reported conditional-load refusal.
    pub(crate) conditional_provider_limit: bool,
    /// Import analysis reached a depth or aggregate work bound; its ambient effects are unknown.
    pub imports_limited: bool,
    /// The first import analysis bound reached, retained for internal diagnostics.
    pub(crate) import_limit: Option<ImportLimit>,
    /// Intrinsic direct eval may write lexical bindings without ordinary assignment references.
    pub direct_eval: bool,
    /// A `vi.doMock` or `vi.doUnmock`, or a mock call the framework does not hoist outside a
    /// top-level statement, changes module state at its execution point; a hoisted mock call
    /// outside the top level makes the framework refuse the file.
    pub non_hoisted_mock: bool,
    /// Reachable top-level mock calls the framework does not hoist, in source order.
    pub in_place_mocks: Vec<InPlaceMock>,
    /// A `vi.mock` factory, hoisted or in place, is not an inline function or proven spy option.
    pub unreadable_mock_factory: bool,
    /// A `test.extend` fixture value cannot be represented without evaluating user code.
    pub unreadable_fixture: bool,
    /// The module can read non-registration, non-assertion framework utilities. An invocation
    /// proof must account for their setup/mocking semantics even when a read is in a callback.
    pub setup_access: bool,
    /// Setup capability left after the shared mock-receiver proof, for closed caller expansion
    /// only. This does not prove a setup call inert or a helper module safe to load.
    pub(crate) runner_setup_access: bool,
    /// Registering calls, in source order.
    pub sites: Vec<Site>,
    /// Imports of project modules that may register while they load, by where the import starts.
    pub loads: Vec<u32>,
    /// Registration values and calls whose behavior cannot be proved.
    pub escapes: Vec<Escape>,
    /// Nodes whose value is a registration function (`test.extend({...})`, `describe`), so the
    /// normal form can tell building one from creating an object.
    pub registration_values: HashSet<NodeId>,
}

/// Whether intrinsic eval can write lexical state outside the static reference graph.
pub(crate) fn direct_eval(parsed: &Parsed) -> bool {
    let tree = &parsed.tree;
    tree.nodes()
        .filter(|&node| tree.kind(node) == "CallExpression")
        .filter_map(|node| tree.child(node, "callee"))
        .map(|callee| tree.inner(callee))
        .any(|callee| {
            tree.kind(callee) == "Identifier"
                && tree.text(callee, "name") == Some("eval")
                && !matches!(
                    parsed.scopes.name_at(tree.span(callee).start),
                    Some(crate::lang::Name::Reference(Some(_)))
                )
        })
}

/// The export name standing for "registers while the module loads".
const ON_LOAD: &str = "\0load";
/// Export-map marker: a derived registration API carries an unreadable fixture context.
const UNREADABLE_FIXTURE: &str = "\0fixture";
/// How many imports deep a module's exports are followed. Reaching it refuses the whole root, so
/// it sits above real import chains; the analysis and byte caps below bound the work.
const MAX_DEPTH: usize = 32;
/// Uncached module analysis attempts allowed by one pass over a root inventory.
const MAX_IMPORT_ANALYSES: usize = 64;
/// Passes allowed when a refused pass leaves new complete module proofs in the cache.
const MAX_IMPORT_ANALYSIS_PASSES: usize = 3;
/// Source bytes admitted to uncached import analysis by one root inventory reading.
const MAX_IMPORT_SOURCE_BYTES: usize = 8 * 1024 * 1024;
/// Estimated parse and export-summary bytes retained for repeated imports in one pass.
const MAX_IMPORT_RETAINED_BYTES: usize = 8 * 1024 * 1024;
/// Estimated bytes for static link summaries held by the active module analyses.
const MAX_LINKED_SUMMARY_BYTES: usize = 8 * 1024 * 1024;

/// Which bounded import resource stopped one root's inventory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ImportLimitKind {
    /// The import chain passed [`MAX_DEPTH`].
    Depth,
    /// The root exhausted its bounded passes of [`MAX_IMPORT_ANALYSES`] uncached analyses.
    Analyses,
    /// Imported sources would pass the reading's source allowance.
    SourceBytes,
    /// A static link would exceed the active analyses' retention allowance.
    LinkedSummaryBytes,
}

/// The bounded import resource that ended the final pass over one root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ImportLimit {
    /// The exhausted bound.
    pub(crate) kind: ImportLimitKind,
    /// The first module refused in the final pass, relative to the root when it is inside it.
    pub(crate) module: PathBuf,
    /// The import depth requested for that module.
    pub(crate) depth: usize,
    /// Uncached analyses attempted across all passes, including a source refused by the byte bound.
    pub(crate) analyses: usize,
    /// Imported source bytes admitted before the refusal.
    pub(crate) bytes: usize,
}

impl ImportLimit {
    /// A root-independent diagnostic for reports.
    pub(crate) fn detail(&self) -> String {
        let bound = match self.kind {
            ImportLimitKind::Depth => "depth",
            ImportLimitKind::Analyses => "module-analysis count",
            ImportLimitKind::SourceBytes => "source-byte work",
            ImportLimitKind::LinkedSummaryBytes => "linked-summary byte",
        };
        let module = self.module.to_string_lossy().replace('\\', "/");
        format!(
            "import analysis reached its {bound} limit at {module} (depth {}, {} analyses, {} source bytes), so imported effects and registrations are unknown",
            self.depth, self.analyses, self.bytes
        )
    }
}

/// A successful parse whose incomplete export analysis may be repeated in this pass.
#[derive(Debug)]
struct ParsedImport {
    source: String,
    parsed: Parsed,
    refused_exports: Option<RefusedExports>,
    bytes: usize,
}

/// The only project lookup in the normal analysis of the retained export map.
#[derive(Debug)]
struct SourceLimitEdge {
    specifier: String,
    dependency: PathBuf,
}

/// Exports computed with one direct parser-limited child and no other project lookups.
#[derive(Debug)]
struct RefusedExports {
    edge: SourceLimitEdge,
    exports: ModuleExports,
}

/// The project lookups that the owned AST's import and re-export routes actually make.
#[derive(Default)]
struct ProjectImports {
    seen: bool,
    sole_source_limit: Option<SourceLimitEdge>,
    direct_cycle_edges: Option<HashSet<PathBuf>>,
    /// The first lookup already performed while validating a replay that missed.
    resolved_first: Option<Option<PathBuf>>,
    /// The resolved project file of the most recent lookup, including a replay.
    last_resolved: Option<PathBuf>,
    /// Whether the most recent project lookup satisfied the exact relative-source check.
    last_unique_relative: bool,
}

/// The exact scope under which the requested module was summarized.
#[derive(Debug, PartialEq, Eq, Hash)]
struct CycleContext {
    ancestors: Box<[PathBuf]>,
    module: PathBuf,
}

/// A partial export summary, with an ancestor witness when all project edges cut directly.
#[derive(Debug)]
struct CyclicExports {
    exports: ModuleExports,
    required_ancestors: Option<std::num::NonZeroUsize>,
}

/// Work already spent by one root reading; a refusal stops its remaining import analyses.
#[derive(Debug)]
struct ImportWork {
    /// Analyses completed by earlier passes over this root.
    prior_analyses: usize,
    /// Analyses attempted by the current pass.
    analyses: usize,
    /// Aggregate imported source bytes admitted by every pass over this root.
    bytes: usize,
    /// The byte ceiling shared by every pass over this root.
    source_bytes_limit: usize,
    /// Whether this pass consulted the project source view, even on a cache hit.
    source_view_read: std::cell::Cell<bool>,
    /// Lookups that cut or reused a cut on an active path. Their ancestors are partial.
    cycle_cuts: usize,
    /// Cycle-cut summaries scoped to this root reading and its retries.
    cycle_exports: HashMap<CycleContext, CyclicExports>,
    /// The part of retained_bytes that may be carried through a retry.
    cycle_bytes: usize,
    refusal: Option<ImportLimit>,
    /// Source paths the parser refused on a source limit in this pass.
    source_limit_refusals: HashSet<PathBuf>,
    /// Owned syntax for successfully parsed ancestors of unreadable imports.
    parsed_imports: HashMap<PathBuf, ParsedImport>,
    /// Estimated bytes retained for parses and cycle summaries, including entries in active use.
    retained_bytes: usize,
    /// Estimated retained link bytes charged to the current frame and its ancestors.
    linked_summary_bytes: usize,
    /// Export replay validations attempted in this pass, separately bounded by the analysis cap.
    replay_checks: usize,
    /// Whether completed cache entries are the only lasting effects of this pass.
    retry_safe: bool,
}

impl Default for ImportWork {
    /// Starts a root read with the full import source limit and no work spent.
    fn default() -> Self {
        Self {
            prior_analyses: 0,
            analyses: 0,
            bytes: 0,
            source_bytes_limit: MAX_IMPORT_SOURCE_BYTES,
            source_view_read: std::cell::Cell::new(false),
            cycle_cuts: 0,
            cycle_exports: HashMap::new(),
            cycle_bytes: 0,
            refusal: None,
            source_limit_refusals: HashSet::new(),
            parsed_imports: HashMap::new(),
            retained_bytes: 0,
            linked_summary_bytes: 0,
            replay_checks: 0,
            retry_safe: true,
        }
    }
}

/// Export names whose value registers when called, per project module and globals setting (a
/// project with globals reads free names as the API), shared by every file of one run.
#[derive(Debug, Default)]
pub struct Modules {
    sources: crate::lang::Sources,
    cache: crate::memory::RetainedMap<(PathBuf, (bool, Formatting)), ModuleExports>,
    /// Each config's isolation proof and the analysis root used for its package scope.
    isolation: crate::memory::RetainedMap<PathBuf, (PathBuf, Option<bool>)>,
    /// Advances only when a new complete module proof enters `cache`.
    cache_generation: usize,
    active: HashSet<PathBuf>,
    /// Reset between roots; incomplete ancestor proofs never enter the shared cache.
    work: ImportWork,
}

/// What one run's inventory reads besides the module itself.
#[derive(Clone, Copy, Debug)]
pub struct Setting<'a> {
    /// The framework's API.
    pub dialect: &'a Dialect,
    /// Whether free names are the API.
    pub globals: bool,
    /// The analysis root: imports resolving outside it are not followed.
    pub root: &'a Path,
    /// The file's Vitest major, which decides the members its API values have.
    pub major: Formatting,
}

impl Setting<'_> {
    /// The key a module's analysis under this setting is cached by.
    fn key(&self, path: &Path) -> (PathBuf, (bool, Formatting)) {
        (path.to_path_buf(), (self.globals, self.major))
    }
}

impl Modules {
    /// One private cache belongs to one source authority for its whole lifetime.
    pub(crate) fn with_sources(sources: crate::lang::Sources) -> Self {
        Self {
            sources,
            ..Self::default()
        }
    }

    /// Observe the configuration access before reading the TypeScript emission options.
    fn emit_options(&self, path: &Path, root: &Path) -> Option<crate::lang::EmitOptions> {
        self.work.source_view_read.set(true);
        self.sources.emit_options(path, root)
    }

    /// Observe a configuration check even when its result is already cached.
    fn transform_config_known(&self, path: &Path) -> bool {
        self.work.source_view_read.set(true);
        self.sources.transform_config_known(path)
    }

    /// Whether ordinary discovery leaves `path` on Vitest's default module collection. Reuses
    /// a configuration's proof while its analysis root is the same.
    fn default_module_collection(&mut self, path: &Path, root: &Path, source: &str) -> bool {
        self.work.source_view_read.set(true);
        let sources = self.sources.clone();
        crate::framework::vitest::config::default_module_collection(path, root, source, &sources, {
            |config, root| match self.isolation.get(config) {
                Some((proved_in, fresh)) if proved_in == root => *fresh,
                _ => {
                    let fresh =
                        crate::framework::vitest::config::fresh_isolation(config, root, &sources);
                    self.isolation
                        .insert(config.to_path_buf(), (root.to_path_buf(), fresh));
                    fresh
                }
            }
        })
    }
}

thread_local! {
    /// Modules a reading followed and could not parse, on the analyzing thread.
    static UNREAD_IMPORTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Takes whether the calling thread followed a module it could not parse since the last take.
pub(crate) fn take_unread_imports() -> bool {
    UNREAD_IMPORTS.with(|count| count.replace(0)) > 0
}

/// The registration sites described by `input`, following project imports through `modules`.
pub fn inventory(input: Input<'_>, modules: &mut Modules) -> Inventory {
    reading::read(input, modules, MAX_IMPORT_SOURCE_BYTES)
}

#[cfg(test)]
mod tests;

impl crate::memory::HeapBytes for Modules {
    /// Charge retained export maps and active-set capacity, never temporary parsed trees.
    fn heap_bytes(&self) -> usize {
        let Self {
            // The owning Run charges this shared catalog once, alongside the module cache.
            sources: _,
            cache,
            isolation,
            cache_generation: _,
            active,
            work: _,
        } = self;
        cache
            .heap_bytes()
            .saturating_add(isolation.heap_bytes())
            .saturating_add(active.heap_bytes())
    }
}
