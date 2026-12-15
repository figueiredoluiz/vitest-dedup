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

mod module;
#[cfg(test)]
pub(crate) use module::take_mock_bindings;
mod reach;
pub mod runners;

use crate::framework::{Dialect, Formatting, Registers};
use crate::lang::{NodeId, Parsed, Span};
use crate::memory::HeapBytes;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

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

/// What an export of a module holds, for the modules importing it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Export {
    /// The API's namespace, which nothing replaces.
    Namespace,
    /// A registration function the API's module exports, re-exported as it is.
    Api {
        /// The registration category exposed by the binding.
        registers: Registers,
        /// Its terminal dialect API module, borrowed from immutable dialect data.
        module: &'static str,
        /// Its terminal export name, retained through renamed barrel exports.
        name: &'static str,
    },
    /// A framework registration value exported through a local alias or builder.
    Derived(Registers),
    /// A function or value that registers when called.
    Wrapper(Reach),
    /// A stable sequence-selected fixture builder, usable through an isolated module chain.
    StoredSequenceBuilder,
    /// An eager task registration effect, stored under an internal load key.
    EagerLoad,
}

/// The most distinct providers one state keeps. A dependency graph that reaches more is not
/// reconciled provider by provider: it withholds and reports.
const MAX_TRACKED_PROVIDERS: usize = 256;

/// Conditional registration state carried across static project dependencies.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum ConditionalLoad {
    /// No proved conditional registration provider reached.
    #[default]
    None,
    /// Exactly one proved conditional registration provider reached, named by the digest of
    /// the provider module's path: a module registry evaluates a helper once, so the same
    /// helper reached through two imports or two barrels is one provider.
    One {
        /// Reached only through runtime namespace re-exports, which forward no load of their
        /// own. A path that forwards the provider's load instead (a direct import, a named
        /// re-export or a plain star) already records it where that import stands, so any such
        /// path clears this.
        through_namespace: bool,
        /// [`crate::normal::digest`] of the provider module's path.
        provider: u64,
    },
    /// Distinct providers reached, each with whether it stands behind no load recorded here.
    /// How many tests they register together is not read.
    Multiple {
        providers: BTreeMap<u64, bool>,
        /// More distinct providers were reached than are kept: one of them may stand behind no
        /// recorded load, so the state withholds and reports.
        overflowing: bool,
    },
}

impl ConditionalLoad {
    /// Fold another dependency state into this one. One provider reached twice is still one
    /// provider, and stands behind no recorded load only while no path records it, whatever the
    /// order of the statements that reach it; two different providers withhold. Each provider
    /// reached costs one step of an ordered map that holds at most [`MAX_TRACKED_PROVIDERS`].
    fn absorb(&mut self, other: &Self) {
        match (&mut *self, other) {
            (_, Self::None) => {}
            (Self::None, state) => *self = state.clone(),
            (
                Self::One {
                    through_namespace,
                    provider,
                },
                Self::One {
                    through_namespace: other_through_namespace,
                    provider: other_provider,
                },
            ) if *provider == *other_provider => *through_namespace &= *other_through_namespace,
            (
                state,
                Self::One {
                    through_namespace,
                    provider,
                },
            ) => {
                let (providers, overflowing) = state.map();
                fold(providers, overflowing, *provider, *through_namespace);
            }
            (
                state,
                Self::Multiple {
                    providers: others,
                    overflowing: overflow,
                },
            ) => {
                let (providers, overflowing) = state.map();
                for (provider, unrecorded) in others {
                    fold(providers, overflowing, *provider, *unrecorded);
                }
                // What the other state stopped keeping stands behind no recorded load here too.
                *overflowing |= *overflow;
            }
        }
    }

    /// This state as the map of the providers it reaches and whether it stopped keeping any, a
    /// single provider included.
    ///
    /// The callers arrive with a state that is not [`Self::None`].
    fn map(&mut self) -> (&mut BTreeMap<u64, bool>, &mut bool) {
        if let Self::One {
            through_namespace,
            provider,
        } = *self
        {
            *self = Self::Multiple {
                providers: BTreeMap::from([(provider, through_namespace)]),
                overflowing: false,
            };
        }
        match self {
            Self::Multiple {
                providers,
                overflowing,
            } => (providers, overflowing),
            _ => unreachable!("a state past `None` holds one provider or a map"),
        }
    }

    /// Whether distinct providers are reached.
    fn is_multiple(&self) -> bool {
        matches!(self, Self::Multiple { .. })
    }

    /// Whether distinct providers are reached and at least one stands behind no load recorded
    /// here, or more were reached than are kept.
    fn withholds_unrecorded(&self) -> bool {
        match self {
            Self::Multiple {
                providers,
                overflowing,
            } => *overflowing || providers.values().any(|held| *held),
            _ => false,
        }
    }

    /// Whether exactly one proved provider is reached only through runtime namespace
    /// re-exports, regardless of which helper module it names.
    fn is_single_provider_through_namespace(&self) -> bool {
        matches!(
            self,
            Self::One {
                through_namespace: true,
                ..
            }
        )
    }

    /// Mark what was reached as standing behind no load here: a runtime namespace re-export
    /// forwards none, so whatever recorded a provider inside the dependency does not reach the
    /// module importing it.
    fn through_namespace(&self) -> Self {
        match self {
            Self::One { provider, .. } => Self::One {
                through_namespace: true,
                provider: *provider,
            },
            Self::Multiple {
                providers,
                overflowing,
            } => Self::Multiple {
                providers: providers.keys().map(|provider| (*provider, true)).collect(),
                overflowing: *overflowing,
            },
            Self::None => Self::None,
        }
    }
}

/// Record where one more provider stands: behind no recorded load unless every path that
/// reached it here records one. A provider past [`MAX_TRACKED_PROVIDERS`] is not kept.
fn fold(
    providers: &mut BTreeMap<u64, bool>,
    overflowing: &mut bool,
    provider: u64,
    unrecorded: bool,
) {
    if providers.len() >= MAX_TRACKED_PROVIDERS && !providers.contains_key(&provider) {
        *overflowing = true;
        return;
    }
    providers
        .entry(provider)
        .and_modify(|held| *held &= unrecorded)
        .or_insert(unrecorded);
}

impl crate::memory::HeapBytes for ConditionalLoad {
    /// One provider is inline. An ordered map keeps at most eleven entries to a node with their
    /// keys, edges and parent link, and is never less than half full: six words an entry covers
    /// it. Its root node alone is fourteen words, whatever it holds.
    fn heap_bytes(&self) -> usize {
        match self {
            Self::Multiple { providers, .. } => providers
                .len()
                .saturating_mul(6)
                .max(14)
                .saturating_mul(std::mem::size_of::<usize>()),
            _ => 0,
        }
    }
}

/// A module's named exports and its separate single-provider conditional load proof.
#[derive(Clone, Debug, Default)]
struct ModuleExports {
    names: HashMap<String, Export>,
    conditional: ConditionalLoad,
    load_events: LoadEvents,
    /// This module and its static runtime dependencies are proved safe to evaluate.
    safe_dependency: bool,
}

/// The complete producers evaluated by an admitted load, when the proof can retain them all.
#[derive(Clone, Debug, Default)]
enum LoadEvents {
    #[default]
    Opaque,
    Empty,
    Known(Arc<[PathBuf]>),
}

impl LoadEvents {
    /// Expose the proved identities, including a proof of no contributions.
    fn paths(&self) -> Option<&[PathBuf]> {
        match self {
            Self::Opaque => None,
            Self::Empty => Some(&[]),
            Self::Known(paths) => Some(paths),
        }
    }
}

impl Export {
    /// A later star needs the same proven terminal binding, not merely the same reach.
    fn through_star(self, prior: Option<Self>, first: bool, spelled: bool) -> Self {
        match self {
            Self::Wrapper(_) | Self::EagerLoad => self,
            _ if !spelled
                && (first || (matches!(self, Self::Api { .. }) && prior == Some(self))) =>
            {
                self
            }
            _ => Self::Wrapper(Reach::Tasks),
        }
    }

    /// What a name holds when it is reached twice: the widest reach of two wrappers, and anything
    /// else that disagrees may be either.
    fn widest(self, other: Self) -> Self {
        match (self, other) {
            (Self::Wrapper(left), Self::Wrapper(right)) => Self::Wrapper(left.max(right)),
            (Self::EagerLoad, _) | (_, Self::EagerLoad) => Self::EagerLoad,
            (Self::StoredSequenceBuilder, other) | (other, Self::StoredSequenceBuilder) => other,
            (left, right) if left == right => left,
            _ => Self::Wrapper(Reach::Tasks),
        }
    }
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

/// A registration function read as a value rather than called.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Escape {
    /// Where the value is read.
    pub offset: u32,
    /// The expression reading it, cut to 80 characters.
    pub text: String,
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
    /// Registering calls, in source order.
    pub sites: Vec<Site>,
    /// Imports of project modules that may register while they load, by where the import starts.
    pub loads: Vec<u32>,
    /// Registration functions read as values.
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

/// Whether a module can read framework setup utilities whose effects this inventory does not model.
/// This is deliberately a capability refusal, not a prediction of which calls are hoisted.
pub(crate) fn setup_access(parsed: &Parsed, setting: Setting) -> bool {
    use crate::lang::{Declaration, Imported, Name};
    let tree = &parsed.tree;
    let safe = |name: &str| {
        setting.dialect.registration(name).is_some()
            || setting
                .dialect
                .assertions
                .iter()
                .any(|entry| entry.name == name)
    };
    for symbol in parsed.scopes.symbols() {
        let Declaration::Import {
            import,
            specifier,
            ref imported,
            ..
        } = parsed.scopes.symbol(symbol).declaration
        else {
            continue;
        };
        if tree.text(import, "importKind") == Some("type")
            || tree.text(specifier, "importKind") == Some("type")
        {
            continue;
        }
        if tree
            .child(import, "source")
            .and_then(|node| tree.text(node, "value"))
            .is_some_and(|source| setting.dialect.is_api_module(source))
            && !matches!(imported, Imported::Named(name) if safe(name))
        {
            return true;
        }
    }
    for statement in tree.list(tree.root(), "body").into_iter().flatten() {
        if tree.kind(statement) == "ExportNamedDeclaration"
            && tree.text(statement, "exportKind") != Some("type")
            && tree
                .child(statement, "source")
                .and_then(|node| tree.text(node, "value"))
                .is_some_and(|source| setting.dialect.is_api_module(source))
            && tree
                .list(statement, "specifiers")
                .into_iter()
                .flatten()
                .any(|specifier| {
                    tree.text(specifier, "exportKind") != Some("type")
                        && tree
                            .child(specifier, "local")
                            .is_none_or(|local| !safe(&crate::lang::export_name(tree, local)))
                })
        {
            return true;
        }
    }
    tree.nodes().any(|node| {
        tree.kind(node) == "Identifier"
            && parsed.scopes.name_at(tree.span(node).start) == Some(Name::Reference(None))
            && tree.text(node, "name").is_some_and(|name| {
                setting
                    .dialect
                    .namespaces
                    .iter()
                    .any(|entry| entry.name == name)
                    && !safe(name)
            })
    })
}

/// The export name standing for "registers while the module loads".
const ON_LOAD: &str = "\0load";
/// Export-map marker: a derived registration API carries an unreadable fixture context.
const UNREADABLE_FIXTURE: &str = "\0fixture";
/// Export-map marker: every holder of the framework receiver this module can run is tracked, and
/// so is every module it loads. Absent means not proved, never "no receiver".
const RECEIVER_TRACKED: &str = "\0receiver";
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

/// Which bounded import resource stopped one root's inventory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ImportLimitKind {
    /// The import chain passed [`MAX_DEPTH`].
    Depth,
    /// The root exhausted its bounded passes of [`MAX_IMPORT_ANALYSES`] uncached analyses.
    Analyses,
    /// Imported sources would pass [`MAX_IMPORT_SOURCE_BYTES`].
    SourceBytes,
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
    /// The first lookup already performed while validating a replay that missed.
    resolved_first: Option<Option<PathBuf>>,
    /// The resolved project file of the most recent lookup, including a replay.
    last_resolved: Option<PathBuf>,
    /// Whether the most recent project lookup satisfied the exact relative-source check.
    last_unique_relative: bool,
}

/// A cycle result belongs to its sorted active ancestors and resolved dependency.
type CycleContext = (Vec<PathBuf>, PathBuf);

/// Work already spent by one root reading; a refusal stops its remaining import analyses.
#[derive(Debug)]
struct ImportWork {
    /// Analyses completed by earlier passes over this root.
    prior_analyses: usize,
    /// Analyses attempted by the current pass.
    analyses: usize,
    /// Aggregate imported source bytes admitted by every pass over this root.
    bytes: usize,
    /// Lookups that cut or reused a cut on an active path. Their ancestors are partial.
    cycle_cuts: usize,
    /// Cycle-cut summaries scoped to this root reading and its retries.
    cycle_exports: HashMap<CycleContext, ModuleExports>,
    /// The part of retained_bytes that may be carried through a retry.
    cycle_bytes: usize,
    refusal: Option<ImportLimit>,
    /// Source paths the parser refused on a source limit in this pass.
    source_limit_refusals: HashSet<PathBuf>,
    /// Owned syntax for successfully parsed ancestors of unreadable imports.
    parsed_imports: HashMap<PathBuf, ParsedImport>,
    /// Estimated bytes retained for parses and cycle summaries, including entries in active use.
    retained_bytes: usize,
    /// Export replay validations attempted in this pass, separately bounded by the analysis cap.
    replay_checks: usize,
    /// Whether completed cache entries are the only lasting effects of this pass.
    retry_safe: bool,
}

impl Default for ImportWork {
    fn default() -> Self {
        Self {
            prior_analyses: 0,
            analyses: 0,
            bytes: 0,
            cycle_cuts: 0,
            cycle_exports: HashMap::new(),
            cycle_bytes: 0,
            refusal: None,
            source_limit_refusals: HashSet::new(),
            parsed_imports: HashMap::new(),
            retained_bytes: 0,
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

    /// Whether ordinary discovery leaves `path` on Vitest's default module collection. Reuses
    /// a configuration's proof while its analysis root is the same.
    fn default_module_collection(&mut self, path: &Path, root: &Path, source: &str) -> bool {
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

    /// Record only the first refusal: later imports stop before they can replace its cause.
    fn refuse(&mut self, kind: ImportLimitKind, path: &Path, setting: Setting, depth: usize) {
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

    /// Preserve the diagnostic and retry restriction for a fresh or replayed parser refusal.
    fn record_unread_import(&mut self) {
        self.work.retry_safe = false;
        UNREAD_IMPORTS.with(|count| count.set(count.get() + 1));
    }

    /// Follow a project import and observe whether it was the only lookup and hit a source limit.
    fn project_exports(
        &mut self,
        from: &Path,
        specifier: &str,
        setting: Setting,
        depth: usize,
        imports: &mut ProjectImports,
    ) -> Option<ModuleExports> {
        let resolved = imports
            .resolved_first
            .take()
            .unwrap_or_else(|| self.sources.resolve(from, specifier, setting.root));
        let exports = resolved
            .as_ref()
            .map(|path| self.exports(path, setting, depth));
        // The consumers of `last_unique_relative` all conjoin it with this summary's
        // `safe_dependency`, so a summary that cannot prove safety skips the metadata work.
        imports.last_unique_relative = exports
            .as_ref()
            .is_some_and(|summary| summary.safe_dependency)
            && resolved.as_deref().is_some_and(|file| {
                self.sources
                    .unique_relative_source(from, specifier, file, setting.root)
            });
        imports.sole_source_limit = if imports.seen {
            None
        } else {
            resolved
                .as_ref()
                .filter(|path| self.work.source_limit_refusals.contains(*path))
                .map(|dependency| SourceLimitEdge {
                    specifier: specifier.to_owned(),
                    dependency: dependency.clone(),
                })
        };
        imports.last_resolved = resolved;
        imports.seen = true;
        exports
    }

    /// Replay one direct source refusal after rechecking its resolution and depth.
    fn replay_refused_exports(
        &mut self,
        path: &Path,
        setting: Setting,
        depth: usize,
        proof: &RefusedExports,
        imports: &mut ProjectImports,
    ) -> Option<ModuleExports> {
        if depth >= MAX_DEPTH || self.work.replay_checks >= MAX_IMPORT_ANALYSES {
            return None;
        }
        self.work.replay_checks += 1;
        let confined_before = crate::lang::confinement_refusals();
        let refused_before = crate::lang::manifest_refusals();
        let resolved = self
            .sources
            .resolve(path, &proof.edge.specifier, setting.root);
        if resolved.as_ref() != Some(&proof.edge.dependency)
            || !self
                .work
                .source_limit_refusals
                .contains(&proof.edge.dependency)
            || crate::lang::confinement_refusals() != confined_before
            || crate::lang::manifest_refusals() != refused_before
        {
            // The source matched exactly, so the normal analysis will make this same first lookup.
            imports.resolved_first = Some(resolved);
            return None;
        }
        // The source read still counts against the byte limit. No full export analysis ran.
        self.work.analyses -= 1;
        self.record_unread_import();
        Some(proof.exports.clone())
    }

    /// Reuse the owned parse of unchanged text, and reuse exports only with a rechecked source proof.
    fn parsed_exports(
        &mut self,
        path: &Path,
        source: String,
        setting: Setting,
        depth: usize,
    ) -> Result<ModuleExports, crate::lang::Refusal> {
        let mut imports = ProjectImports::default();
        if let Some((key, entry)) = self.work.parsed_imports.remove_entry(path) {
            if entry.source == source {
                // The caller's active-path guard prevents re-entry while the entry is borrowed.
                let replayed = entry.refused_exports.as_ref().and_then(|proof| {
                    self.replay_refused_exports(path, setting, depth, proof, &mut imports)
                });
                let exports = replayed.unwrap_or_else(|| {
                    module::analyse(
                        path,
                        &source,
                        &entry.parsed,
                        setting,
                        self,
                        depth,
                        &mut imports,
                    )
                    .1
                });
                self.work.parsed_imports.insert(key, entry);
                return Ok(exports);
            }
            self.work.retained_bytes -= entry.bytes;
        }
        let parsed = crate::lang::parse_project(path, &source, &self.sources, setting.root)?;
        let confined_before = crate::lang::confinement_refusals();
        let refused_before = crate::lang::manifest_refusals();
        let unread_before = UNREAD_IMPORTS.with(std::cell::Cell::get);
        let exports = module::analyse(path, &source, &parsed, setting, self, depth, &mut imports).1;
        let unread = UNREAD_IMPORTS.with(std::cell::Cell::get) - unread_before;
        if self.work.refusal.is_none() && unread > 0 {
            let key = path.to_path_buf();
            let mut bytes = parsed
                .proof_bytes()
                .saturating_add(source.capacity())
                .saturating_add(key.capacity())
                .saturating_add(std::mem::size_of::<(PathBuf, ParsedImport)>());
            let remaining = MAX_IMPORT_RETAINED_BYTES - self.work.retained_bytes;
            if bytes <= remaining {
                let refused_exports = imports.sole_source_limit.and_then(|edge| {
                    let retained = edge
                        .specifier
                        .capacity()
                        .saturating_add(edge.dependency.capacity())
                        .saturating_add(exports.heap_bytes());
                    if unread == 1
                        && crate::lang::confinement_refusals() == confined_before
                        && crate::lang::manifest_refusals() == refused_before
                        && retained <= remaining - bytes
                    {
                        bytes += retained;
                        Some(RefusedExports {
                            edge,
                            exports: exports.clone(),
                        })
                    } else {
                        None
                    }
                });
                self.work.parsed_imports.insert(
                    key,
                    ParsedImport {
                        source,
                        parsed,
                        refused_exports,
                        bytes,
                    },
                );
                self.work.retained_bytes += bytes;
            }
        }
        Ok(exports)
    }

    /// The current active ancestors, in a stable order, and the requested module.
    fn cycle_context(&self, path: &Path) -> CycleContext {
        let mut active: Vec<_> = self.active.iter().cloned().collect();
        active.sort_unstable();
        (active, path.to_path_buf())
    }

    /// The registering exports of the module at `path`, with what each may register, analysed
    /// once unless a bound cut the analysis short. An empty map after a cutoff is partial:
    /// the root's inventory records the refusal and cannot license comparison claims.
    fn exports(&mut self, path: &Path, setting: Setting, depth: usize) -> ModuleExports {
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
        if depth > MAX_DEPTH {
            self.refuse(ImportLimitKind::Depth, path, setting, depth);
            return ModuleExports::default();
        }
        if self.work.source_limit_refusals.contains(path) {
            self.record_unread_import();
            return ModuleExports::default();
        }
        if !self.active.insert(path.to_path_buf()) {
            self.work.cycle_cuts += 1;
            return ModuleExports::default();
        }
        if self.work.analyses >= MAX_IMPORT_ANALYSES {
            self.active.remove(path);
            self.refuse(ImportLimitKind::Analyses, path, setting, depth);
            return ModuleExports::default();
        }
        self.work.analyses += 1;
        let cycle_cuts_before = self.work.cycle_cuts;
        let confined_before = crate::lang::confinement_refusals();
        let refused_before = crate::lang::manifest_refusals();
        let unread_before = UNREAD_IMPORTS.with(std::cell::Cell::get);
        let mut unparsed = None;
        let exports = self
            .sources
            .read(path)
            .and_then(|source| {
                if source.len() > MAX_IMPORT_SOURCE_BYTES - self.work.bytes {
                    self.refuse(ImportLimitKind::SourceBytes, path, setting, depth);
                    return None;
                }
                self.work.bytes += source.len();
                match self.parsed_exports(path, source, setting, depth) {
                    Ok(exports) => Some(exports),
                    Err(refusal) => {
                        unparsed = Some(refusal);
                        None
                    }
                }
            })
            .unwrap_or_default();
        self.active.remove(path);
        if let Some(refusal) = unparsed {
            if refusal == crate::lang::Refusal::SourceLimit {
                self.work.source_limit_refusals.insert(key.0);
            }
            self.record_unread_import();
            return exports;
        }
        // A module whose analysis saw a confinement refusal, a refused package manifest or a module
        // it could not parse is not cached, as with a cut: the next file re-reads it and records
        // its own refusal instead of inheriting silence.
        let reusable = crate::lang::confinement_refusals() == confined_before
            && crate::lang::manifest_refusals() == refused_before
            && UNREAD_IMPORTS.with(std::cell::Cell::get) == unread_before;
        if !reusable {
            self.work.retry_safe = false;
        }
        if self.work.refusal.is_none() && reusable {
            if self.work.cycle_cuts == cycle_cuts_before {
                if self.cache.insert(key, exports.clone()).is_none() {
                    self.cache_generation = self.cache_generation.saturating_add(1);
                }
            } else {
                let context = context.unwrap_or_else(|| self.cycle_context(path));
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
        exports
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

/// The registration sites of the module at `path`, following project imports through `modules`.
pub fn inventory(
    path: &Path,
    source: &str,
    parsed: &Parsed,
    setting: Setting,
    modules: &mut Modules,
) -> Inventory {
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
        let found = module::analyse(
            path,
            source,
            parsed,
            setting,
            modules,
            0,
            &mut ProjectImports::default(),
        )
        .0;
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
            modules.work.source_limit_refusals = HashSet::new();
            modules.work.parsed_imports = HashMap::new();
            modules.work.cycle_exports = HashMap::new();
            modules.work.cycle_bytes = 0;
            modules.work.retained_bytes = 0;
            return found;
        }
        prior_analyses = prior_analyses.saturating_add(modules.work.analyses);
        bytes = modules.work.bytes;
        cycle_exports = std::mem::take(&mut modules.work.cycle_exports);
        cycle_bytes = modules.work.cycle_bytes;
    }
    unreachable!("the bounded import retry loop always returns")
}

#[cfg(test)]
mod tests;

impl crate::memory::HeapBytes for Export {
    /// Cached registration reach is inline; exhaustively account for every export kind.
    fn heap_bytes(&self) -> usize {
        match self {
            Self::Namespace | Self::StoredSequenceBuilder | Self::EagerLoad => 0,
            Self::Api { registers, .. } | Self::Derived(registers) => registers.heap_bytes(),
            Self::Wrapper(Reach::Hook | Reach::Hooks | Reach::Tasks) => 0,
        }
    }
}

impl crate::memory::HeapBytes for ModuleExports {
    /// Charge the export table and provider lists. Shared load identities are charged per summary.
    fn heap_bytes(&self) -> usize {
        let load_bytes = match &self.load_events {
            LoadEvents::Known(events) => events.iter().fold(
                std::mem::size_of_val(events.as_ref())
                    .saturating_add(2 * std::mem::size_of::<usize>()),
                |bytes, path| bytes.saturating_add(path.heap_bytes()),
            ),
            LoadEvents::Empty | LoadEvents::Opaque => 0,
        };
        self.names
            .heap_bytes()
            .saturating_add(self.conditional.heap_bytes())
            .saturating_add(load_bytes)
    }
}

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
