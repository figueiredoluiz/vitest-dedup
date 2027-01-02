//! The inventory of one module.

mod analysis;
mod api_values;
mod bindings;
mod callability;
mod callee;
mod closed_wrappers;
mod collection;
mod exporting;
mod fixture;
mod import_origins;
pub(crate) mod lifecycle;
mod links;
mod mock_receivers;
mod mocking;
mod reachability;
mod receivers;
mod reexports;
mod registrations;
mod runtime_links;
mod selection;
mod sites;
mod stored_builders;
#[cfg(test)]
mod tests;

use super::imports::ProjectImport;
use super::reach::ReachIndex;
use super::{
    ConditionalLoad, Escape, Export, InPlaceMock, Inventory, Label, LoadEvents, ModuleExports,
    Modules, ProjectImports, Provenance, Reach, Setting, Site, SiteKind, MAX_TRACKED_PROVIDERS,
    ON_LOAD, UNREADABLE_FIXTURE,
};
use crate::framework::{Chain, Formatting, Mocking, Registers};
use crate::lang::{
    bound_symbols, callee_link, export_name, fresh_array_own_slot, fresh_object_own_field,
    logical_results, member_name, property_name, value_role, CalleeLinkKind, Declaration, Field,
    Imported, ModuleExpressions, Name, NodeId, Parsed, Span, SymbolId, Tree, ValueRole,
};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(super) use analysis::{analyse, runner_setup_access};
use mock_receivers::MockNamespaces;

/// The global bindings that hold the global object.
const GLOBAL_OBJECTS: [&str; 4] = ["globalThis", "global", "window", "self"];

#[cfg(test)]
thread_local! {
    static RESOLUTIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static MOCK_BINDINGS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static MOCK_USES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static LINKED_SUMMARIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Return and clear the number of mock receiver bindings classified on this thread.
#[cfg(test)]
pub(crate) fn take_mock_bindings() -> usize {
    MOCK_BINDINGS.with(|bindings| bindings.replace(0))
}

/// Reset and return this thread's mock receiver read visits for bounded-work regressions.
#[cfg(test)]
pub(crate) fn take_mock_uses() -> usize {
    MOCK_USES.with(|uses| uses.replace(0))
}

/// Reset and return the export summaries this thread's modules have retained for their links.
#[cfg(test)]
pub(super) fn take_linked_summaries() -> usize {
    LINKED_SUMMARIES.with(|summaries| summaries.replace(0))
}

/// Reset and return this thread's resolver entries for deterministic work regressions.
#[cfg(test)]
pub(super) fn take_resolutions() -> usize {
    RESOLUTIONS.with(|resolutions| resolutions.replace(0))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Origin {
    /// A registration function (or one built from it) registering this.
    Api(Registers),
    /// The API as a namespace: `import * as v`, the in-source member.
    Namespace,
    /// A function whose call may register, and what.
    Wrapper(Reach),
    /// An imported framework-derived registration value, not an arbitrary callable body.
    Derived(Registers),
}

impl Origin {
    /// The existing wrapper reach, retaining a separate origin for framework-derived values.
    fn reach(self) -> Option<Reach> {
        match self {
            Self::Wrapper(reach) => Some(reach),
            Self::Derived(Registers::Hook(_)) => Some(Reach::Hook),
            Self::Derived(_) => Some(Reach::Tasks),
            _ => None,
        }
    }
}

/// What binding analysis proves about a bare registration value.
#[derive(Clone, Copy)]
enum RegistrationBinding {
    /// An unwritten, named framework registration import.
    FrameworkImport,
    /// A value with registration provenance, and its declarator when it holds the callable.
    Alias(Option<NodeId>),
}

/// A followed static link's export summary and what its resolution proved about the edge.
struct Linked {
    /// Shared with the export summary and repeated links to the same module.
    names: Arc<HashMap<String, Export>>,
    conditional: ConditionalLoad,
    load_events: LoadEvents,
    /// Receiver tracking from this link's own summary, independent of shared names.
    receivers_tracked: bool,
    /// A unique relative import of a safe dependency whose transform config is known.
    admitted: bool,
}

/// The import's proved producers and whether it carried an existing load placeholder.
struct ImportLoad {
    offset: u32,
    events: LoadEvents,
    recorded: bool,
}

/// Keep exact producer paths up to the same bound as the conditional provider summary.
fn insert_load_event(events: &mut Option<BTreeSet<PathBuf>>, path: &Path) {
    let Some(paths) = events else { return };
    if paths.contains(path) {
        return;
    }
    if paths.len() >= MAX_TRACKED_PROVIDERS {
        *events = None;
    } else {
        paths.insert(path.to_path_buf());
    }
}

/// A forwarded load contributes its producer paths, or makes the combined count opaque.
fn forward_load_events(events: &mut Option<BTreeSet<PathBuf>>, forwarded: Option<&[PathBuf]>) {
    let Some(forwarded) = forwarded else {
        *events = None;
        return;
    };
    for path in forwarded {
        if events.is_none() {
            break;
        }
        insert_load_event(events, path);
    }
}

/// Whether a module this module loads may hold the framework receiver out of this module's sight.
#[derive(Clone, Copy)]
enum Link {
    /// A builtin, the framework, or a followed module whose own receivers are all tracked.
    Trusted,
    /// Anything this analysis cannot vouch for.
    Untracked,
}

/// Which registration results may participate while alias origins settle.
#[derive(Clone, Copy, PartialEq, Eq)]
enum AliasPhase {
    /// Settle exact API origins before joining uncertain arms.
    Exact,
    /// Collect mixed results that read proved bare aliases.
    Proved,
    /// All alias collection is complete, so the remaining API shapes may join.
    Settled,
}

/// When a call of the framework's mocking namespace changes module state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MockCall {
    /// A hoisted member written the way the framework hoists it: it applies before the imports.
    Hoisted,
    /// A hoisted member reached through any other spelling: it runs where it is written.
    InPlace,
    /// A member whose state changes only where the call runs.
    Dynamic,
}

/// One step of a callee chain, from the root outwards.
#[derive(Clone, Copy, Debug)]
enum Step<'t> {
    Member(&'t str),
    Call,
}

/// An input link to follow or the registration root proved for a chain.
enum ChainStep<'t> {
    Link(NodeId, Step<'t>),
    Root(Origin, Provenance),
}

/// What a callee chain reads as when applied to its root.
struct Applied {
    /// What calling it registers, if anything.
    registers: Option<Registers>,
    /// Whether the last member builds another registration function not called yet.
    pending: bool,
    /// Whether a table will return a plain function with no registration members.
    tabled: bool,
    /// How many leading steps a test function's registration member (`test.skip.describe`)
    /// supersedes.
    start: usize,
}

/// The value, registration and source identity derived from one callee-chain application.
struct ResolvedCallee<'t> {
    /// What the expression holds, including an uncalled builder.
    value: Origin,
    /// What calling it registers, when admitted.
    registration: Option<SiteKind>,
    /// The provenance attached to an admitted registration.
    provenance: Provenance,
    /// The complete chain, including any superseded prefix.
    steps: Vec<Step<'t>>,
    /// Whether the first member selects the registration API from a namespace.
    namespace_root: bool,
    /// The first step retained in the registration record.
    start: usize,
    /// The superseding registration member, unless its prefix may run project code.
    member: Option<NodeId>,
}

/// The context used only when an export route needs a fresh project link.
struct ExportLookup<'a> {
    modules: &'a mut Modules,
    imports: &'a mut ProjectImports,
    depth: usize,
}

/// The names and load facts retained by the export pass for inventory assembly.
struct RecordedExports {
    names: HashMap<String, Export>,
    conditional: ConditionalLoad,
    load_events: Option<BTreeSet<PathBuf>>,
    /// Exact root offsets after the shared effect and all-link proofs.
    root_loads: Option<CollectionLoads>,
}

/// Registration and builder facts collected after module links settle.
struct ModuleRegistrations {
    sites: Vec<Found>,
    stored_builders: HashSet<SymbolId>,
    eager: bool,
}

/// The analysis of one module.
struct Module<'s> {
    path: &'s Path,
    source: &'s str,
    tree: &'s Tree,
    parsed: &'s Parsed,
    setting: Setting<'s>,
    origins: HashMap<SymbolId, Origin>,
    /// The alias pass in progress, or its completed state.
    alias_phase: AliasPhase,
    /// Functions of this module whose body holds a registration, by the symbol naming them, with
    /// what calling them may register.
    wrappers: HashMap<SymbolId, Reach>,
    /// Functions of this module whose returned value may be a registration function: calling
    /// what one returns may register tests.
    returners: HashSet<SymbolId>,
    /// Direct framework bindings and local aliases, with any proof of the value they hold.
    registration_bindings: HashMap<SymbolId, RegistrationBinding>,
    /// Direct invocations whose selected value may register tasks.
    direct_task_calls: HashSet<NodeId>,
    /// Direct invocations that register one ordinary test through an empty stored builder.
    stored_test_calls: HashSet<NodeId>,
    /// The sole dependency allowed by the named builder's receiver proof.
    builder_provider: std::cell::OnceCell<Option<NodeId>>,
    /// Import preservation and emitted decorator references for the selected TypeScript config.
    import_emission: std::cell::OnceCell<Option<(bool, HashSet<SymbolId>)>>,
    loads: Vec<ImportLoad>,
    values: HashSet<NodeId>,
    /// Bindings declared more than once, replacing their value.
    redeclared: HashSet<SymbolId>,
    /// Whether a direct `eval` may write any binding of the module.
    evaluates: bool,
    /// Globals the module writes through the global object, `None` for a key only known when it
    /// runs, which may be any of them.
    rewritten_globals: HashSet<Option<String>>,
    /// Mock receiver origins by symbol, shared by the inventory passes over this module.
    mock_namespaces: std::cell::RefCell<MockNamespaces>,
    /// Set while one scan runs: origins and wrappers cannot change until it ends, so neither can a
    /// callee chain's answer.
    scanning: std::cell::Cell<bool>,
    /// During a scan, nodes from which a callee chain reaches no registration root. A chain through
    /// one of them reaches none either, so a chain of `n` calls is walked once, not `n` times.
    dead_chains: std::cell::RefCell<HashSet<NodeId>>,
    /// An imported registration API was built with a fixture value this core cannot model.
    imported_unreadable_fixture: bool,
    /// Static module links proved erased or resolved to a safe project dependency.
    safe_links: HashSet<NodeId>,
    /// Single-provider conditional load forwarded through runtime imports in a dependency.
    conditional_dependency: ConditionalLoad,
    /// Combined conditional load state observed across root imports.
    root_conditional: ConditionalLoad,
    /// The single root import that evaluates the proved conditional namespace helper.
    selected_namespace_import: Option<NodeId>,
    /// The export summary of each followed static module link, read once and shared by repeated
    /// links to one specifier.
    linked: HashMap<NodeId, Linked>,
    /// What each runtime module link proves about the framework receiver.
    links: HashMap<NodeId, Link>,
    /// Static links the TypeScript transform removes: they neither load nor expose anything.
    erased_links: HashSet<NodeId>,
    /// Whether every holder of the framework receiver is tracked, once computed.
    receivers: Option<bool>,
    /// Stored fixture builders turned into opaque wrappers because a receiver is untracked.
    demoted: HashSet<SymbolId>,
}

/// Existing mock effects consumed by the module collection proof and inventory output.
struct ModuleMocks {
    non_hoisted: bool,
    in_place: Vec<InPlaceMock>,
}

/// The recorded proof of whether the module can be used as a collection dependency.
struct DependencyProof {
    selected_tests: Option<ModuleExpressions>,
    transform_needed: bool,
    safe: bool,
}

/// The admitted load placeholders and the reporting decision for conditional providers.
struct CollectionLoads {
    collected: bool,
    reports_withheld: bool,
    offsets: Vec<u32>,
}

/// The output sites and escapes derived from the same registration scan.
struct SiteOutputs {
    sites: Vec<Site>,
    escapes: Vec<Escape>,
}

/// Existing module facts gathered before constructing the caller-visible inventory.
struct InventoryFacts {
    mocks: ModuleMocks,
    loads: CollectionLoads,
    outputs: SiteOutputs,
    unreadable_fixture: bool,
}

/// A registering call: node, span, kind, chain, provenance, and inline fixture use.
type Found = (NodeId, Span, SiteKind, Vec<String>, Provenance, bool);

/// A declarator, its binding pattern and its initializer.
type InitializedDeclarator = (NodeId, NodeId, NodeId);

/// The private export-cache key recording that a derived test API has unreadable fixtures.
fn unreadable_fixture_export(name: &str) -> String {
    format!("{UNREADABLE_FIXTURE}:{name}")
}

/// A direct, non-optional invocation of the expression.
fn direct_call(tree: &Tree, callee: NodeId) -> Option<NodeId> {
    let call = callee_link(tree, tree.outer_parent(callee)?)?;
    (call.kind == CalleeLinkKind::Call
        && tree.inner(call.input) == callee
        && !tree.flag(call.node, "optional"))
    .then_some(call.node)
}

/// Whether an export statement or specifier is erased: it loads nothing and exports no value.
fn type_only(tree: &Tree, node: NodeId) -> bool {
    tree.text(node, "exportKind") == Some("type")
}

/// The `(local, exported)` names of an export statement's specifiers.
fn specifiers(tree: &Tree, statement: NodeId) -> Vec<(NodeId, NodeId)> {
    tree.list(statement, "specifiers")
        .into_iter()
        .flatten()
        .filter(|&specifier| !type_only(tree, specifier))
        .filter_map(|specifier| {
            Some((
                tree.child(specifier, "local")?,
                tree.child(specifier, "exported")?,
            ))
        })
        .collect()
}
