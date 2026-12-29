//! Execution of already proved runner steps.

mod lifecycle;
mod reading;

use super::*;

pub(super) struct Execution<'a> {
    pub module: Module<'a>,
    pub function: NodeId,
    pub parameters: &'a [inventory::runners::Parameter],
    pub steps: &'a [inventory::runners::Step],
    pub actual: Vec<Value>,
    pub parent: Option<&'a Frame>,
    pub depth: usize,
}

struct Location<'a> {
    module: Module<'a>,
    relative: &'a Path,
    steps: &'a [inventory::runners::Step],
    hooks: &'a [NodeId],
}

struct StepOutputs<'a> {
    frame: &'a Frame,
    cases: HashMap<u32, Vec<TestCase>>,
    hooks: HashMap<NodeId, LifecycleHook>,
    invocation: Invocation,
}

struct LiveFrame {
    frame: Frame,
    found: Inventory,
}

impl Planner<'_> {
    /// Normalize one frame, interleaving direct registrations and child invocations.
    pub(super) fn execute(&mut self, request: Execution<'_>, run: &mut Run) -> Option<Invocation> {
        let relative = run
            .sources
            .relative(request.module.path, self.setting.root)?;
        let span = request.module.parsed.tree.span(request.function);
        let active = (relative.clone(), span.start, span.end);
        if !self.active.insert(active.clone()) {
            return None;
        }
        let result = self.execute_active(&request, &relative, run);
        self.active.remove(&active);
        result
    }

    /// Charge frame work, verify the source snapshot, and promote bindings for selected steps.
    fn prepare_frame(
        &mut self,
        request: &Execution<'_>,
        relative: &Path,
        run: &mut Run,
    ) -> Option<LiveFrame> {
        let Execution {
            module,
            function,
            parameters,
            steps,
            actual,
            parent,
            ..
        } = request;
        let (module, function, parent) = (*module, *function, *parent);
        let parsed = module.parsed;
        self.left = self.left.checked_sub(steps.len().max(1))?;
        let mut found = self.invocation_inventory(module, parent, run)?;
        if let Some(known) = self.sources.get(relative) {
            if known.text != module.source {
                return None;
            }
        } else {
            self.sources.insert(
                relative.to_path_buf(),
                InvocationSource {
                    text: module.source.to_owned(),
                    lines: None,
                },
            );
        }
        let mut frame = self.frame(
            module,
            FrameRequest {
                function,
                parameters,
                actual,
                parent,
            },
        )?;
        frame.promote_inventory(parsed, &mut found);
        self.inventory_copy_work(&found)?;
        frame.inventory = Some(Box::new(found.clone()));
        frame.registrations = if relative == self.owner {
            self.registrations.clone()
        } else {
            HashSet::new()
        };

        Self::select_frame_tests(parsed, steps, &mut frame)?;
        Some(LiveFrame { frame, found })
    }

    /// Admit direct tests while leaving hook context with the caller.
    fn select_frame_tests(
        parsed: &Parsed,
        steps: &[inventory::runners::Step],
        frame: &mut Frame,
    ) -> Option<()> {
        for step in steps {
            match step {
                inventory::runners::Step::Registration(node, Registers::Test) => {
                    check_frame_test(parsed, *node, frame)?;
                    frame.sites.insert(*node);
                }
                // The caller owns lifecycle context. These declarations are captured below
                // without entering the helper test frame's ambient context.
                inventory::runners::Step::Registration(node, Registers::Hook(_)) => {
                    frame.registrations.insert(*node);
                }
                inventory::runners::Step::Call(_) => {}
                _ => return None,
            }
        }
        Some(())
    }

    /// Read direct records once before replaying the proved registration and call order.
    fn execute_active(
        &mut self,
        request: &Execution<'_>,
        relative: &Path,
        run: &mut Run,
    ) -> Option<Invocation> {
        let live = self.prepare_frame(request, relative, run)?;
        let frame = &live.frame;
        let module = request.module;
        let hook_sites: Vec<_> = request
            .steps
            .iter()
            .filter_map(|step| match step {
                inventory::runners::Step::Registration(node, Registers::Hook(_)) => Some(*node),
                _ => None,
            })
            .collect();
        let location = Location {
            module,
            relative,
            steps: request.steps,
            hooks: &hook_sites,
        };
        let mut direct = self.read_direct_cases(&location, frame, run)?;
        direct
            .diagnostics
            .extend(self.read_hook_diagnostics(&location, frame, run)?);
        let (normalized_hooks, scheduling_safe, mock_uses) =
            self.normalize_hooks(&location, &live, run)?;
        let invocation = Invocation {
            scheduling_safe,
            tests: Vec::new(),
            hooks: Vec::new(),
            mock_uses,
            diagnostic_hooks: direct.diagnostics,
        };
        self.interleave_steps(
            request,
            StepOutputs {
                frame,
                cases: direct.cases,
                hooks: normalized_hooks,
                invocation,
            },
            run,
        )
    }

    /// Append direct and nested records in execution order with separate child call identities.
    fn interleave_steps(
        &mut self,
        request: &Execution<'_>,
        mut outputs: StepOutputs<'_>,
        run: &mut Run,
    ) -> Option<Invocation> {
        let module = request.module;
        let frame = outputs.frame;
        let steps = request.steps;
        let tree = &module.parsed.tree;
        for &step in steps {
            match step {
                inventory::runners::Step::Registration(node, Registers::Test) => outputs
                    .invocation
                    .tests
                    .extend(outputs.cases.remove(&tree.span(node).start)?),
                inventory::runners::Step::Registration(node, Registers::Hook(_)) => {
                    outputs.invocation.hooks.push(outputs.hooks.remove(&node)?);
                }
                inventory::runners::Step::Call(call) => {
                    // A nested call is its own execution: two calls of one runner inside a
                    // helper register two runtime cases each time the helper runs.
                    self.invocation.push(tree.span(call).start);
                    let nested = self.call(
                        CallRequest {
                            module,
                            call,
                            parent: Some(frame),
                            depth: request.depth,
                        },
                        run,
                    );
                    self.invocation.pop();
                    let nested = nested?;
                    outputs.invocation.scheduling_safe &= nested.scheduling_safe;
                    outputs.invocation.tests.extend(nested.tests);
                    outputs.invocation.hooks.extend(nested.hooks);
                    outputs.invocation.mock_uses.extend(nested.mock_uses);
                    outputs
                        .invocation
                        .diagnostic_hooks
                        .extend(nested.diagnostic_hooks);
                }
                _ => return None,
            }
        }
        Some(outputs.invocation)
    }
}

/// Require a known title and a two-argument inline callback without a receiver dependency.
fn check_frame_test(parsed: &Parsed, node: NodeId, frame: &Frame) -> Option<()> {
    let tree = &parsed.tree;
    let callback = normal::callback(tree, &parsed.scopes, node, true)?;
    if !callback.inline || tree.list(node, "arguments").len() != 2 {
        return None;
    }
    let callback = callback.function?;
    if tree
        .child(callback, "body")
        .is_some_and(|body| crate::lang::uses_receiver(tree, &parsed.scopes, body))
    {
        return None;
    }
    title(parsed, node, Some(frame))?;
    Some(())
}
