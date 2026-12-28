//! Admission phases for one complete caller's invocation batch.

mod closure;
mod hooks;

use super::returned::ReturnedCalls;
use super::{
    positions, Batch, CallRequest, Expansion, ImportedHook, Invocation, Module, Planner, Run,
    Setting, TemplateCache, MAX_FACTORY_INVENTORY_BYTES, MAX_LINE_INDEX_BYTES, MAX_WORK,
};
use crate::framework::Chain;
use crate::inventory::{Inventory, Label, Site, SiteKind};
use crate::lang::{Declaration, NodeId, SymbolId};
use crate::normal::titles;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

/// A closed caller must prove every invocation and its surrounding module effects as one batch.
pub(super) fn closed_batch(
    module: Module<'_>,
    found: &Inventory,
    setting: Setting<'_>,
    run: &mut Run,
) -> Option<Batch> {
    let mut batch = Candidate::new(module, found, setting, run)?;
    let caller_context = hooks::context(&mut batch, run)?;
    batch.prepare_returned(run)?;
    let templates = batch.templates()?;
    let calls = batch.calls()?;
    closure::titles(&mut batch, &templates)?;
    let expansions = batch.expand_calls(&calls, run)?;
    hooks::scheduling(caller_context.as_deref(), &expansions)?;
    closure::complete(&batch, run, &calls, &templates)?;
    Some(batch.finish(expansions, templates, caller_context))
}

/// State reachable only after the caller's initial collection and source authority checks.
struct Candidate<'a> {
    module: Module<'a>,
    found: &'a Inventory,
    helpers: HashMap<SymbolId, closure::Helper>,
    positions: positions::Positions,
    planner: Planner<'a>,
    checked_bindings: HashSet<SymbolId>,
}

impl<'a> Candidate<'a> {
    /// Establishes one caller, one set of invocation allowances, and one closed statement walk.
    fn new(
        module: Module<'a>,
        found: &'a Inventory,
        setting: Setting<'a>,
        run: &Run,
    ) -> Option<Self> {
        let parsed = module.parsed;
        let helpers = closure::local_helpers(parsed);
        if !closure::can_expand(parsed, found) {
            return None;
        }
        let owner = run.sources.relative(module.path, setting.root)?;
        let mut planner = Planner {
            setting,
            owner,
            sources: BTreeMap::new(),
            remaining_line_index_bytes: MAX_LINE_INDEX_BYTES,
            remaining_factory_inventory_bytes: MAX_FACTORY_INVENTORY_BYTES,
            checked: HashSet::new(),
            read_sizes: HashMap::new(),
            source_bytes: 0,
            active: HashSet::new(),
            left: 2000,
            remaining_work: MAX_WORK,
            runner_templates: TemplateCache::new(),
            factory_templates: TemplateCache::new(),
            caller: parsed,
            unwritten_caller_bindings: HashSet::new(),
            registrations: HashSet::new(),
            inert_statements: None,
            invocation: Vec::new(),
            preparing: false,
            mutation_sites: HashMap::new(),
            local_templates: HashSet::new(),
        };
        let mut positions = positions::collect(parsed, found, &mut planner.remaining_work)?;
        planner.registrations = positions.registrations.clone();
        if !positions.inert_statements.is_empty() {
            planner.inert_statements =
                Some(Rc::new(std::mem::take(&mut positions.inert_statements)));
        }
        Some(Self {
            module,
            found,
            helpers,
            positions,
            planner,
            checked_bindings: HashSet::new(),
        })
    }

    /// Records derived sites before any returned invocation normalizes their bodies.
    fn prepare_returned(&mut self, run: &mut Run) -> Option<()> {
        self.planner.preparing = true;
        for (binding, _) in &self.positions.returned_bindings {
            self.planner.returned(
                ReturnedCalls {
                    caller: self.module,
                    binding,
                    depth: 8,
                },
                run,
            )?;
        }
        self.planner.preparing = false;
        Some(())
    }

    /// A site outside closed positions must belong to a local helper's template.
    fn templates(&self) -> Option<HashSet<NodeId>> {
        let tree = &self.module.parsed.tree;
        let mut templates = self.planner.local_templates.clone();
        for site in &self.found.sites {
            if site.labels.is_empty()
                || self.positions.stated.contains_key(&site.node)
                || self.positions.result_sites.contains(&site.node)
                || templates.contains(&site.node)
            {
                continue;
            }
            let enclosing = tree
                .ancestors(site.node)
                .find(|&node| tree.is_function(node));
            if !enclosing.is_some_and(|function| {
                self.helpers
                    .values()
                    .any(|helper| helper.function == function)
            }) {
                return None;
            }
            templates.insert(site.node);
        }
        Some(templates)
    }

    /// Selects wrapper calls whose statement and scope were proved and bounds the two call routes.
    fn calls(&self) -> Option<Vec<&'a Site>> {
        let positions = &self.positions;
        let calls: Vec<_> = self
            .found
            .sites
            .iter()
            .filter(|site| {
                matches!(site.kind, SiteKind::Wrapper(_))
                    && !positions.result_sites.contains(&site.node)
                    && site
                        .labels
                        .iter()
                        .all(|label| matches!(label, Label::RegistrationBody))
                    && positions.stated.get(&site.node).is_some_and(|statement| {
                        positions.top_level_statements.contains(statement)
                            || positions.suite_statements.contains(statement)
                    })
            })
            .collect();
        let returned = &positions.returned_bindings;
        let returned_calls = returned
            .iter()
            .map(|(binding, _)| binding.calls.len())
            .sum::<usize>();
        if (calls.is_empty() && returned.is_empty()) || calls.len() > 2000 || returned_calls > 2000
        {
            return None;
        }
        Some(calls)
    }

    /// Retains the inert skip and todo chains and charges any deferred title proof.
    fn check_title(&mut self, site: &Site) -> Option<()> {
        let parsed = self.module.parsed;
        let tree = &parsed.tree;
        let inert = site.chain.iter().all(|member| {
            matches!(
                self.planner.setting.dialect.chain_member(member),
                Some(Chain::Skip | Chain::Todo)
            )
        });
        if !site.chain.is_empty() && !inert {
            return None;
        }
        let arguments = tree.list(site.node, "arguments");
        if arguments.len() != 2
            || !arguments[1].is_some_and(|argument| tree.is_function(tree.inner(argument)))
        {
            return None;
        }
        if titles::title(parsed, site.node).is_none() {
            let (_, spent) = arguments[0].and_then(|title| {
                titles::title_within(parsed, title, self.planner.remaining_work())
            })?;
            self.planner.charge(spent)?;
        }
        Some(())
    }

    /// Runs returned members before ordinary wrappers, as in the closed-position plan.
    fn expand_calls(&mut self, calls: &[&Site], run: &mut Run) -> Option<Vec<Expansion>> {
        let mut expansions = self.expand_returned(run)?;
        self.planner.factory_templates = TemplateCache::new();
        for &call in calls {
            expansions.push(self.expand_wrapper(call.node, run)?);
        }
        Some(expansions)
    }

    /// Preserves the factory site and each admitted returned member in their execution order.
    fn expand_returned(&mut self, run: &mut Run) -> Option<Vec<Expansion>> {
        let mut expansions = Vec::new();
        for (binding, in_suite) in &self.positions.returned_bindings {
            let (symbol, invocations) = self.planner.returned(
                ReturnedCalls {
                    caller: self.module,
                    binding,
                    depth: 8,
                },
                run,
            )?;
            self.checked_bindings.insert(symbol);
            expansions.push(Expansion {
                scheduling_safe: true,
                call: binding.factory_call,
                tests: Vec::new(),
                sources: Vec::new(),
                hooks: Vec::new(),
                diagnostic_hooks: Vec::new(),
            });
            for (call, invocation) in invocations {
                expansions.push(invocation_expansion(call, invocation, *in_suite)?);
            }
        }
        Some(expansions)
    }

    /// Proves a direct imported or local wrapper and composes its admitted caller context.
    fn expand_wrapper(&mut self, call: NodeId, run: &mut Run) -> Option<Expansion> {
        let parsed = self.module.parsed;
        let tree = &parsed.tree;
        let callee = tree.inner(tree.child(call, "callee")?);
        if tree.kind(callee) != "Identifier" {
            return None;
        }
        let symbol = parsed.scopes.symbol_at(tree.span(callee).start)?;
        if !matches!(
            parsed.scopes.symbol(symbol).declaration,
            Declaration::Import { .. }
        ) && !self.helpers.contains_key(&symbol)
        {
            return None;
        }
        self.checked_bindings.insert(symbol);
        self.planner.invocation = vec![tree.span(call).start];
        let invocation = self.planner.call(
            CallRequest {
                module: self.module,
                call,
                parent: None,
                depth: 8,
            },
            run,
        )?;
        let in_suite = self
            .positions
            .stated
            .get(&call)
            .is_some_and(|statement| self.positions.suite_statements.contains(statement));
        invocation_expansion(call, invocation, in_suite)
    }

    /// Attaches source and mutation facts only to a completed batch.
    fn finish(
        mut self,
        mut expansions: Vec<Expansion>,
        templates: HashSet<NodeId>,
        caller_context: Option<String>,
    ) -> Batch {
        let tree = &self.module.parsed.tree;
        expansions.sort_by_key(|expansion| tree.span(expansion.call).start);
        let mutation_sites = self
            .planner
            .mutation_sites
            .remove(self.module.path)
            .unwrap_or_default();
        if let Some(last) = expansions.last_mut() {
            last.sources = self
                .planner
                .sources
                .into_iter()
                .map(|(path, source)| (path, source.text))
                .collect();
        }
        let inert_statements = if expansions.is_empty() {
            None
        } else {
            self.planner.inert_statements
        };
        Batch {
            caller_context,
            calls: expansions,
            refused: HashSet::new(),
            templates,
            mutation_sites,
            inert_statements,
        }
    }
}

/// A suite-position call cannot install hooks that would also affect handwritten tests.
fn invocation_expansion(call: NodeId, invocation: Invocation, in_suite: bool) -> Option<Expansion> {
    if in_suite && !invocation.hooks.is_empty() {
        return None;
    }
    Some(Expansion {
        scheduling_safe: invocation.scheduling_safe,
        call,
        tests: invocation.tests,
        sources: Vec::new(),
        hooks: invocation
            .hooks
            .into_iter()
            .map(|hook| ImportedHook { call, hook })
            .collect(),
        diagnostic_hooks: invocation.diagnostic_hooks,
    })
}
