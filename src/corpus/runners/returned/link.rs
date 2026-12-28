//! Source admission for local and imported factory templates.

use super::*;

pub(super) struct FactoryLink<'a> {
    pub import: NodeId,
    pub imported: &'a Imported,
}

impl FactoryLink<'_> {
    fn export_name(&self) -> Option<&str> {
        match self.imported {
            Imported::Named(name) => Some(name.as_str()),
            Imported::Default => Some("default"),
            Imported::Namespace => None,
        }
    }
}

impl Planner<'_> {
    pub(super) fn imported_factory(
        &mut self,
        invocation: FactoryCall<'_, '_>,
        link: FactoryLink<'_>,
        run: &mut Run,
    ) -> Option<Vec<(NodeId, Invocation)>> {
        let FactoryCall { calls, actual } = invocation;
        let caller = calls.caller;
        let name = link.export_name()?;
        let helper = self.imported_source(caller, link.import, run)?;
        let retained = self.imported_factory_template(helper, name, run)?;
        let template = &retained.proof;
        let depth = calls.depth.checked_sub(template.resolution_depth)?;
        self.factory_object_work(&template.parsed, template.function, template.object)?;
        self.admit_dependencies(&template.dependency_bytes, &template.dependencies, run)?;
        let plan = FactoryPlan {
            function: template.function,
            parameters: &template.parameters,
            object: template.object,
            setup: &template.setup,
            work: template.work,
        };
        self.execute_returned(
            FactoryExecution {
                factory: Module {
                    path: &template.path,
                    source: &template.source,
                    parsed: &template.parsed,
                },
                plan,
                inventory: retained.inventory.as_deref(),
                call: FactoryCall {
                    calls: ReturnedCalls { depth, ..calls },
                    actual,
                },
            },
            run,
        )
    }

    pub(super) fn local_factory(
        &mut self,
        invocation: FactoryCall<'_, '_>,
        callee: NodeId,
        run: &mut Run,
    ) -> Option<Vec<(NodeId, Invocation)>> {
        let FactoryCall { calls, actual } = invocation;
        let caller = calls.caller;
        let parsed = caller.parsed;
        let found = self.inventory(caller, run)?;
        let plan =
            inventory::runners::returned_local(parsed, &found, callee, self.remaining_work())
                .ok()?;
        self.factory_object_work(parsed, plan.function, plan.object)?;
        self.execute_returned(
            FactoryExecution {
                factory: caller,
                plan: FactoryPlan {
                    function: plan.function,
                    parameters: &plan.parameters,
                    object: plan.object,
                    setup: &plan.setup,
                    work: plan.work,
                },
                inventory: None,
                call: FactoryCall {
                    calls: ReturnedCalls {
                        depth: calls.depth - 1,
                        ..calls
                    },
                    actual,
                },
            },
            run,
        )
    }

    fn factory_object_work(
        &mut self,
        parsed: &Parsed,
        function: NodeId,
        object: NodeId,
    ) -> Option<()> {
        let tree = &parsed.tree;
        if !tree.span(function).contains(tree.span(object)) {
            return None;
        }
        self.charge(tree.descendants(object).count() + 1)
    }

    /// Reuse construction in this caller while leaving every invocation check in place.
    fn imported_factory_template(
        &mut self,
        path: PathBuf,
        export: &str,
        run: &Run,
    ) -> Option<Rc<FactoryTemplate>> {
        let key = self.template_key(path, export)?;
        if let Some(template) = self.factory_templates.entries.get(&key) {
            return Some(Rc::clone(template));
        }
        let (proof, inventory) = inventory::runners::factory_template(
            inventory::runners::TemplateRequest {
                sources: &run.sources,
                path: &key.0,
                export: &key.1,
                setting: self.inventory_setting(),
            },
            &mut self.remaining_work,
        )
        .ok()?;
        let inventory = inventory.and_then(|found| self.retain_factory_inventory(found));
        self.factory_templates.retain(TemplateRead {
            key,
            nodes: proof.parsed.tree.nodes().count(),
            proof: FactoryTemplate { proof, inventory },
            retained_bytes: |template| template.proof.retained_bytes(),
            remaining_work: &mut self.remaining_work,
            sibling_bytes: self.runner_templates.bytes,
        })
    }
}
