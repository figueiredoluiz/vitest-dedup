//! Invocation frames for owned imported registration templates.
mod batch;
mod execution;
mod factory_result;
mod facts;
mod frame_binding;
mod mock_state;
mod positions;
mod returned;
mod transforms;
mod work;

use super::{Hook, Origin, Run, Setting, TestCase};
use crate::framework::Registers;
use crate::inventory::{self, Inventory, SiteKind};
use crate::lang::{self, Declaration, Imported, Lines, NodeId, Parsed, SymbolId};
use crate::model::{Position, Span};
use crate::normal::{self, Normalizer, Structure};
use execution::Execution;
use factory_result::{returned_leaf, returned_result_binding, ReturnedBinding};
pub(super) use facts::{title, title_in_suite, Batch, Expansion, Frame, ImportedHook, SuiteTitle};
use facts::{Invocation, LifecycleHook, MockUse, ResetEffect};
use frame_binding::{CallRequest, FrameRequest};
use serde_json::Value;
use std::cell::OnceCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use transforms::syntax::transformation_reference;
use transforms::DerivedModifiers;
use work::{TemplateCache, TemplateRead};

type InvocationBindings = HashMap<SymbolId, normal::InvocationValue>;
type TemplateKey = (PathBuf, String);

/// A construction proof may carry the inventory read from its own parsed module.
struct FactoryTemplate {
    proof: inventory::runners::ReturnedTemplate<inventory::runners::Parameter>,
    inventory: Option<Box<Inventory>>,
}

#[cfg(test)]
thread_local! {
    pub(super) static PLANNER_INVENTORY_READS: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
}

/// Initial setup is useful only with the shared proof that every later cell write stays fixed.
fn initial_setup(
    normalizer: &mut Normalizer<'_>,
    callback: NodeId,
    timing: crate::framework::HookTiming,
) -> Option<String> {
    use crate::framework::HookTiming;
    matches!(timing, HookTiming::BeforeAll | HookTiming::BeforeEach)
        .then(|| normalizer.hook_effects(callback))
        .flatten()
}

/// Expand a closed root registration scope; other contexts retain their explicit exclusions.
/// No subset of a failed batch may erase a wrapper's context or claim complete admission.
pub(super) fn expand(
    module: Module<'_>,
    found: &Inventory,
    setting: Setting,
    run: &mut Run,
) -> Batch {
    let binding_work = (run.binding_work, run.diagnostic_binding_work);
    if let Some(batch) = batch::closed_batch(module, found, setting, run) {
        return batch;
    }
    // A file attempts one batch. A refusal discards all its traces and leaves the file's
    // allowances available to the remaining handwritten tests and diagnostic hooks.
    (run.binding_work, run.diagnostic_binding_work) = binding_work;
    let structure = normal::Structure::of(module.parsed, found);
    let normalizer = normal::Normalizer::new(
        module.path,
        module.parsed,
        normal::Setting {
            dialect: setting.dialect,
            root: setting.root,
            exports: &run.exports,
            formatting: setting.formatting,
        },
        &structure,
    );
    let refused = found
        .sites
        .iter()
        .filter(|site| {
            site.kind == SiteKind::Wrapper(inventory::Reach::Tasks)
                && site.provenance != inventory::Provenance::Derived
        })
        .filter_map(|site| {
            normalizer
                .suites_around(site.node)
                .map(|scopes| scopes.last().copied())
        })
        .collect();
    Batch {
        caller_context: None,
        calls: Vec::new(),
        refused,
        templates: HashSet::new(),
        mutation_sites: HashSet::new(),
        inert_statements: None,
    }
}

fn identifier_callee(parsed: &Parsed, call: NodeId) -> Option<(NodeId, SymbolId)> {
    let tree = &parsed.tree;
    let callee = tree.inner(tree.child(call, "callee")?);
    if tree.kind(callee) != "Identifier" {
        return None;
    }
    Some((callee, parsed.scopes.symbol_at(tree.span(callee).start)?))
}

/// One lexical module view; IDs never move from this tree into another module's environment.
#[derive(Clone, Copy)]
pub(super) struct Module<'a> {
    pub path: &'a Path,
    pub source: &'a str,
    pub parsed: &'a Parsed,
}

/// The work one expansion batch may do, in visited nodes and copied or rendered bytes.
const MAX_WORK: usize = 8 * 1024 * 1024;

/// Room for optional line indexes without displacing structural proofs or charging invocations.
const MAX_LINE_INDEX_BYTES: usize = 256 * 1024;

/// Optional factory inventories use their own ceiling so they cannot displace structural proofs.
const MAX_FACTORY_INVENTORY_BYTES: usize = 256 * 1024;

/// The exact source admitted for a relative path during this caller's expansion.
struct InvocationSource {
    text: String,
    lines: Option<Lines>,
}

/// One atomic expansion batch shares its source, work, admission and recursion bounds.
struct Planner<'a> {
    mock_facts: HashMap<(PathBuf, Vec<NodeId>), Rc<inventory::lifecycle::MockEffects>>,
    /// First pass records all derived sites before any returned invocation is normalized.
    preparing: bool,
    mutation_sites: HashMap<PathBuf, HashSet<(u32, u32)>>,
    /// Caller-owned registrations reached only through already proved returned leaves.
    local_templates: HashSet<NodeId>,
    setting: Setting<'a>,
    owner: PathBuf,
    sources: BTreeMap<PathBuf, InvocationSource>,
    remaining_line_index_bytes: usize,
    remaining_factory_inventory_bytes: usize,
    checked: HashSet<PathBuf>,
    read_sizes: HashMap<PathBuf, usize>,
    source_bytes: usize,
    active: HashSet<(PathBuf, u32, u32)>,
    left: usize,
    remaining_work: usize,
    runner_templates: TemplateCache<inventory::runners::Template>,
    factory_templates: TemplateCache<FactoryTemplate>,
    /// Calls in this exact parsed caller can share source-local write checks.
    caller: &'a Parsed,
    unwritten_caller_bindings: HashSet<SymbolId>,
    /// The calling file's top-level registering calls; see [`Frame::registrations`].
    registrations: HashSet<NodeId>,
    /// Shared caller statement proof, meaningful only in the caller's parsed tree.
    inert_statements: Option<Rc<HashSet<NodeId>>>,
    /// The registering calls of the invocation being planned, by start byte, outermost first: the
    /// cases it produces are distinct declarations, one per execution path.
    invocation: Vec<u32>,
}

impl<'a> Planner<'a> {
    /// The parser-independent inventory policy shared by all template readers.
    fn inventory_setting(&self) -> inventory::Setting<'a> {
        inventory::Setting {
            dialect: self.setting.dialect,
            globals: self.setting.globals,
            root: self.setting.root,
            major: self.setting.formatting,
        }
    }

    /// Resolve an imported first-party helper without accepting framework API imports.
    fn imported_source(&self, module: Module<'_>, import: NodeId, run: &Run) -> Option<PathBuf> {
        let tree = &module.parsed.tree;
        let specifier = tree
            .child(import, "source")
            .and_then(|node| tree.text(node, "value"))?;
        if self.setting.dialect.is_api_module(specifier) {
            return None;
        }
        run.sources
            .resolve(module.path, specifier, self.setting.root)
    }
    /// Charge unique dependency sources and retain their completed module proofs.
    fn admit_dependencies(
        &mut self,
        bytes: &[(PathBuf, usize)],
        dependencies: &[PathBuf],
        run: &Run,
    ) -> Option<()> {
        for (path, bytes) in bytes {
            let path = run.sources.relative(path, self.setting.root)?;
            if let Some(known) = self.read_sizes.get(&path) {
                if known != bytes {
                    return None;
                }
            } else {
                self.source_bytes = self.source_bytes.saturating_add(*bytes);
                if self.source_bytes > MAX_WORK {
                    return None;
                }
                self.read_sizes.insert(path, *bytes);
            }
        }
        for dependency in dependencies {
            if !self.checked.contains(dependency) {
                self.checked.insert(dependency.clone());
            }
        }
        Some(())
    }
    /// Refuse work before a duplicated argument or a rendered frame can amplify it further.
    fn charge(&mut self, cost: usize) -> Option<()> {
        self.remaining_work = self.remaining_work.checked_sub(cost)?;
        Some(())
    }

    /// The work the batch may still do.
    fn remaining_work(&self) -> usize {
        self.remaining_work
    }

    /// Charge path and export work before owning a key for either structural proof cache.
    fn template_key(&mut self, path: PathBuf, export: &str) -> Option<TemplateKey> {
        self.charge(path.as_os_str().len().saturating_add(export.len()))?;
        Some((path, export.to_owned()))
    }

    /// Reuse completed structural proofs within this caller's fixed source authority.
    fn runner_template(
        &mut self,
        path: PathBuf,
        export: &str,
        run: &Run,
    ) -> Option<Rc<inventory::runners::Template>> {
        let key = self.template_key(path, export)?;
        if let Some(template) = self.runner_templates.entries.get(&key) {
            return Some(Rc::clone(template));
        }
        let template = inventory::runners::template_with_read_budget(
            inventory::runners::TemplateRequest {
                sources: &run.sources,
                path: &key.0,
                export: &key.1,
                setting: self.inventory_setting(),
            },
            Some(&mut self.remaining_work),
        )
        .ok()?;
        self.runner_templates.retain(TemplateRead {
            key,
            nodes: template.parsed.tree.nodes().count(),
            proof: template,
            retained_bytes: inventory::runners::Template::retained_bytes,
            remaining_work: &mut self.remaining_work,
            sibling_bytes: self.factory_templates.bytes,
        })
    }

    /// Prove an unchanged binding once in the caller, retaining the old charge elsewhere.
    fn prove_unwritten(&mut self, parsed: &Parsed, symbol: SymbolId) -> Option<()> {
        let in_caller = std::ptr::eq(parsed, self.caller);
        if in_caller && self.unwritten_caller_bindings.contains(&symbol) {
            return self.charge(1);
        }
        let references = &parsed.scopes.symbol(symbol).references;
        let cost = if in_caller {
            references.len().saturating_add(1)
        } else {
            parsed.tree.nodes().count()
        };
        self.charge(cost)?;
        lang::proof::unwritten(&parsed.scopes, symbol)?;
        if in_caller {
            self.unwritten_caller_bindings.insert(symbol);
        }
        Some(())
    }

    /// Reuse checked parent facts only after reserving their private invocation copy.
    fn invocation_inventory(
        &mut self,
        module: Module<'_>,
        parent: Option<&Frame>,
        run: &mut Run,
    ) -> Option<Inventory> {
        match parent.and_then(|frame| frame.inventory.as_ref()) {
            Some(found) => {
                self.inventory_copy_work(found)?;
                Some((**found).clone())
            }
            None => self.inventory(module, run),
        }
    }

    /// Read one call's literal arguments under already proved invocation values.
    fn arguments(
        &mut self,
        module: Module<'_>,
        call: NodeId,
        values: &HashMap<SymbolId, Value>,
    ) -> Option<Vec<Value>> {
        let arguments = module.parsed.tree.list(call, "arguments");
        if arguments.len() > 2000 {
            return None;
        }
        arguments
            .into_iter()
            .map(|argument| {
                let (value, spent) = normal::titles::value_within(
                    module.parsed,
                    argument?,
                    values,
                    self.remaining_work(),
                )?;
                self.charge(spent)?;
                self.charge(serde_json::to_vec(&value).ok()?.len())?;
                Some(value)
            })
            .collect()
    }

    /// Read one module's registrations using the planner's shared resolution cache.
    fn inventory(&self, module: Module<'_>, run: &mut Run) -> Option<Inventory> {
        #[cfg(test)]
        PLANNER_INVENTORY_READS.set(PLANNER_INVENTORY_READS.get() + 1);
        let found = inventory::inventory(
            inventory::Input::new(
                module.path,
                module.source,
                module.parsed,
                self.inventory_setting(),
            ),
            &mut run.modules,
        );
        found.import_limit.is_none().then_some(found)
    }
}
