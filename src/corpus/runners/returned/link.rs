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
        let template = inventory::runners::factory_template(
            inventory::runners::TemplateRequest {
                sources: &run.sources,
                path: &helper,
                export: name,
                setting: self.inventory_setting(),
            },
            self.remaining_work(),
        )
        .ok()?;
        let depth = calls.depth.checked_sub(template.resolution_depth)?;
        self.factory_object_work(&template.parsed, template.function, template.object)?;
        self.admit_dependencies(&template.dependency_bytes, &template.dependencies, run)?;
        let plan = inventory::runners::ReturnedPlan {
            function: template.function,
            parameters: template.parameters,
            object: template.object,
            setup: template.setup,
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
                plan,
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
}
