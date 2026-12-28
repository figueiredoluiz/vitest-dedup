//! Preparation and execution of selected returned factory closures.

mod bindings;
mod link;

use super::transforms::{Leaf, LeafPlan};
use super::*;
use link::FactoryLink;

#[derive(Clone, Copy)]
pub(super) struct ReturnedCalls<'a, 'b> {
    pub caller: Module<'a>,
    pub binding: &'b ReturnedBinding,
    pub depth: usize,
}

struct FactoryCall<'a, 'b> {
    calls: ReturnedCalls<'a, 'b>,
    actual: Vec<Value>,
}

struct FactoryExecution<'a, 'b> {
    factory: Module<'a>,
    plan: FactoryPlan<'a>,
    inventory: Option<&'a Inventory>,
    call: FactoryCall<'a, 'b>,
}

/// Construction facts borrowed from a local plan or a retained imported proof.
struct FactoryPlan<'a> {
    function: NodeId,
    parameters: &'a [inventory::runners::Parameter],
    object: NodeId,
    setup: &'a [NodeId],
    work: usize,
}

struct FactoryFrame<'a> {
    module: Module<'a>,
    plan: FactoryPlan<'a>,
    frame: Frame,
    found: &'a Inventory,
}

struct LeafCache<'a> {
    frame: &'a FactoryFrame<'a>,
    plans: HashMap<NodeId, LeafPlan>,
    depth: usize,
}

struct PreparedCall {
    call: NodeId,
    leaf: inventory::runners::Plan,
    actual: Vec<Value>,
    derived: HashMap<NodeId, normal::Modifiers>,
}

struct PreparedFactory<'a> {
    factory: &'a FactoryFrame<'a>,
    calls: ReturnedCalls<'a, 'a>,
    all_derived: HashMap<NodeId, normal::Modifiers>,
}

impl Planner<'_> {
    /// Prove a caller's factory invocation, resolve every selected leaf and instantiate it.
    pub(super) fn returned(
        &mut self,
        calls: ReturnedCalls<'_, '_>,
        run: &mut Run,
    ) -> Option<(SymbolId, Vec<(NodeId, Invocation)>)> {
        if calls.depth == 0 {
            return None;
        }
        let ReturnedCalls {
            caller, binding, ..
        } = calls;
        let parsed = caller.parsed;
        let (callee, symbol) = identifier_callee(parsed, binding.factory_call)?;
        let symbol_binding = parsed.scopes.symbol(symbol);
        self.prove_unwritten(parsed, symbol)?;
        let actual = self.arguments(caller, binding.factory_call, &HashMap::new())?;
        let invocation = FactoryCall { calls, actual };
        let invocations = match &symbol_binding.declaration {
            Declaration::Import {
                import, imported, ..
            } => self.imported_factory(
                invocation,
                FactoryLink {
                    import: *import,
                    imported,
                },
                run,
            )?,
            _ => self.local_factory(invocation, callee, run)?,
        };
        Some((symbol, invocations))
    }

    /// Bind a factory once, prepare its selected closures and execute each with its own arguments.
    fn execute_returned(
        &mut self,
        execution: FactoryExecution<'_, '_>,
        run: &mut Run,
    ) -> Option<Vec<(NodeId, Invocation)>> {
        let FactoryExecution {
            factory,
            plan,
            inventory,
            call: FactoryCall { calls, actual },
        } = execution;
        self.charge(plan.work)?;
        let mut frame = self.frame(
            factory,
            FrameRequest {
                function: plan.function,
                parameters: plan.parameters,
                actual: &actual,
                parent: None,
            },
        )?;
        self.bind_factory_setup(factory, plan.setup, &mut frame)?;
        let fresh;
        let found = match inventory {
            Some(found) => found,
            None => {
                fresh = self.inventory(factory, run)?;
                &fresh
            }
        };
        self.inventory_copy_work(found)?;
        frame.inventory = Some(Box::new(found.clone()));
        let mut factory_frame = FactoryFrame {
            module: factory,
            plan,
            frame,
            found,
        };
        let prepared = self.prepare_returned_calls(&factory_frame, &calls, run)?;
        let all_derived =
            self.record_factory_mutations(factory, &mut factory_frame.frame, &prepared)?;
        if self.preparing {
            self.record_local_templates(&factory_frame, calls.caller.path);
            return Some(Vec::new());
        }
        self.invoke_prepared_leaves(
            PreparedFactory {
                factory: &factory_frame,
                calls,
                all_derived,
            },
            prepared,
            run,
        )
    }

    fn prepare_returned_calls(
        &mut self,
        factory_frame: &FactoryFrame<'_>,
        calls: &ReturnedCalls<'_, '_>,
        run: &mut Run,
    ) -> Option<Vec<PreparedCall>> {
        let FactoryFrame {
            module: factory,
            plan,
            ..
        } = factory_frame;
        if calls.binding.calls.len() > 2000 {
            return None;
        }
        let mut cache = LeafCache {
            frame: factory_frame,
            plans: HashMap::new(),
            depth: calls.depth,
        };
        let mut prepared = Vec::new();
        for member in &calls.binding.calls {
            self.charge(member.path.len().saturating_add(1))?;
            let leaf = returned_leaf(factory.parsed, plan.object, &member.path)?;
            let (leaf_plan, derived) = self.prepare_leaf(&mut cache, leaf, run)?;
            let actual = self.arguments(calls.caller, member.call, &HashMap::new())?;
            prepared.push(PreparedCall {
                call: member.call,
                leaf: leaf_plan,
                actual,
                derived,
            });
        }
        Some(prepared)
    }

    fn prepare_leaf(
        &mut self,
        cache: &mut LeafCache<'_>,
        leaf: NodeId,
        run: &mut Run,
    ) -> Option<LeafPlan> {
        let FactoryFrame {
            module: factory,
            frame,
            found,
            ..
        } = cache.frame;
        if let Some(plan) = cache.plans.get(&leaf) {
            self.leaf_copy_work(&plan.0, &plan.1)?;
            Some(plan.clone())
        } else {
            let leaf_plan = self.returned_leaf_plan(
                Leaf {
                    module: *factory,
                    found,
                    function: leaf,
                    frame,
                    depth: cache.depth,
                },
                run,
            )?;
            self.captured_values(cache.frame, leaf, &leaf_plan.1)?;
            self.leaf_copy_work(&leaf_plan.0, &leaf_plan.1)?;
            cache.plans.insert(leaf, leaf_plan.clone());
            Some(leaf_plan)
        }
    }

    fn record_factory_mutations(
        &mut self,
        factory: Module<'_>,
        frame: &mut Frame,
        prepared: &[PreparedCall],
    ) -> Option<HashMap<NodeId, normal::Modifiers>> {
        self.derived_copy_work(&frame.derived)?;
        let mut all_derived = frame.derived.clone();
        for call in prepared {
            let derived = &call.derived;
            self.derived_copy_work(derived)?;
            all_derived.extend(derived.clone());
        }
        let mutation_sites = self
            .mutation_sites
            .entry(factory.path.to_path_buf())
            .or_default();
        for &node in all_derived.keys() {
            let span = factory.parsed.tree.span(node);
            mutation_sites.insert((span.start, span.end));
        }
        frame.mutation_sites.clone_from(mutation_sites);
        Some(all_derived)
    }

    fn record_local_templates(&mut self, factory_frame: &FactoryFrame<'_>, caller: &Path) {
        let FactoryFrame {
            module: factory,
            plan,
            found,
            ..
        } = factory_frame;
        if factory.path == caller {
            // Construction is proved inert and every result use is a selected, proved call.
            // Unselected returned functions remain dormant, including their nested callbacks.
            let object = factory.parsed.tree.span(plan.object);
            self.local_templates.extend(
                found
                    .sites
                    .iter()
                    .filter(|site| object.contains(factory.parsed.tree.span(site.node)))
                    .map(|site| site.node),
            );
        }
    }

    fn invoke_prepared_leaves(
        &mut self,
        context: PreparedFactory<'_>,
        prepared: Vec<PreparedCall>,
        run: &mut Run,
    ) -> Option<Vec<(NodeId, Invocation)>> {
        let PreparedFactory {
            factory,
            calls,
            all_derived,
        } = context;
        let frame = &factory.frame;
        let mut invocations = Vec::new();
        for PreparedCall {
            call,
            leaf: leaf_plan,
            actual,
            ..
        } in prepared
        {
            self.invocation = vec![
                calls
                    .caller
                    .parsed
                    .tree
                    .span(calls.binding.factory_call)
                    .start,
                calls.caller.parsed.tree.span(call).start,
            ];
            self.frame_facts_copy_work(frame)?;
            let mut parent = frame.clone();
            self.derived_copy_work(&all_derived)?;
            parent.derived.clone_from(&all_derived);
            let invocation = self.execute(
                Execution {
                    module: factory.module,
                    function: leaf_plan.function,
                    parameters: &leaf_plan.parameters,
                    steps: &leaf_plan.steps,
                    actual,
                    parent: Some(&parent),
                    depth: calls.depth,
                },
                run,
            )?;
            invocations.push((call, invocation));
        }
        Some(invocations)
    }
}
