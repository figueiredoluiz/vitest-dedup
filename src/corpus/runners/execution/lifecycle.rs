//! Normalized per-test setup effects for one invocation.

use super::*;

#[derive(Clone, Copy)]
struct HookSource<'a> {
    module: Module<'a>,
    relative: &'a Path,
    lines: &'a OnceCell<Lines>,
    mocks: &'a inventory::lifecycle::MockEffects,
}

struct HookSite {
    node: NodeId,
    timing: crate::framework::HookTiming,
}

struct Schedule<'a> {
    sites: &'a [NodeId],
    callbacks: &'a HashSet<NodeId>,
    normalized: &'a HashMap<NodeId, LifecycleHook>,
    nodes: usize,
}

impl HookSource<'_> {
    /// Diagnostic coordinates and deletion identity stay independent of the lifecycle effect.
    fn declaration(
        &self,
        site: &HookSite,
        planner: &Planner<'_>,
        key: Option<String>,
    ) -> Option<Hook> {
        let tree = &self.module.parsed.tree;
        let lines = self.lines.get_or_init(|| Lines::new(self.module.source));
        let position = |offset| {
            let (line, column) = lines.position(self.module.source, offset);
            Position { line, column }
        };
        Some(Hook {
            path: Some(self.relative.to_path_buf()),
            registration_files: vec![planner.owner.clone()],
            span: Span {
                start: position(tree.span(site.node).start),
                end: position(tree.span(site.node).end),
                start_byte: tree.span(site.node).start,
                end_byte: tree.span(site.node).end,
            },
            timing: site.timing,
            label: planner
                .setting
                .dialect
                .registrations
                .iter()
                .find(|entry| entry.registers == Registers::Hook(site.timing))?
                .canonical,
            scope: None,
            key: key.map(|key| format!("{}\u{0}{key}", self.module.path.display())),
        })
    }
}

impl Planner<'_> {
    pub(super) fn normalize_hooks(
        &mut self,
        location: &Location<'_>,
        live: &LiveFrame,
        run: &Run,
    ) -> Option<(HashMap<NodeId, LifecycleHook>, bool, Vec<MockUse>)> {
        let module = location.module;
        let parsed = module.parsed;
        let LiveFrame { frame, found } = live;
        let structure = Structure::of(parsed, found);
        let mut hook_normalizer = Normalizer::new(
            module.path,
            parsed,
            normal::Setting {
                dialect: self.setting.dialect,
                root: self.setting.root,
                exports: &run.exports,
                formatting: self.setting.formatting,
            },
            &structure,
        )
        .for_registration(frame.function, frame.bindings.clone());
        let mocks = self.mock_effects(module, found)?;
        let lines = OnceCell::new();
        let source = HookSource {
            module,
            relative: location.relative,
            lines: &lines,
            mocks: &mocks,
        };
        let (normalized_hooks, callbacks) =
            self.normalize_hook_sites(source, location.steps, &mut hook_normalizer)?;
        drop(lines);
        let scheduled: Vec<_> = frame.sites.iter().chain(location.hooks).copied().collect();
        let scheduling_safe = self.lifecycle_schedule(
            &mut hook_normalizer,
            Schedule {
                sites: &scheduled,
                callbacks: &callbacks,
                normalized: &normalized_hooks,
                nodes: parsed.tree.nodes().count(),
            },
            &mocks,
        )?;
        let mock_uses = Self::mock_uses(module, frame, &mocks);
        Some((normalized_hooks, scheduling_safe, mock_uses))
    }

    /// Only the selected registration steps supply active hook callbacks and effects.
    fn normalize_hook_sites(
        &mut self,
        source: HookSource<'_>,
        steps: &[inventory::runners::Step],
        normalizer: &mut Normalizer<'_>,
    ) -> Option<(HashMap<NodeId, LifecycleHook>, HashSet<NodeId>)> {
        let tree = &source.module.parsed.tree;
        let mut normalized = HashMap::new();
        let mut callbacks = HashSet::new();
        for step in steps {
            let inventory::runners::Step::Registration(node, Registers::Hook(timing)) = step else {
                continue;
            };
            let site = HookSite {
                node: *node,
                timing: *timing,
            };
            normalized.insert(*node, self.hook(source, site, normalizer)?);
            callbacks.insert(tree.inner(tree.list(*node, "arguments")[0]?));
        }
        Some((normalized, callbacks))
    }

    /// Fixed setup preserves the existing synchrony proof; general effects read intrinsic facts.
    fn lifecycle_schedule(
        &mut self,
        normalizer: &mut Normalizer<'_>,
        schedule: Schedule<'_>,
        mocks: &inventory::lifecycle::MockEffects,
    ) -> Option<bool> {
        Some(
            if mocks.synchronous.is_empty()
                && schedule
                    .normalized
                    .values()
                    .all(|hook| hook.hook.key.is_some())
            {
                normalizer.runner_scheduling_safe(schedule.sites)
            } else {
                self.charge(schedule.nodes.checked_mul(schedule.sites.len().max(1))?)?;
                normalizer.lifecycle_scheduling_safe(schedule.sites, schedule.callbacks, mocks)
            },
        )
    }

    /// Read an imported hook's body under the invocation bindings. A runner with an opaque hook
    /// stays unexpanded: the ordinary test rules do not model that hook's setup semantics.
    fn hook(
        &mut self,
        source: HookSource<'_>,
        site: HookSite,
        normalizer: &mut Normalizer<'_>,
    ) -> Option<LifecycleHook> {
        let HookSite { node, timing } = site;
        let module = source.module;
        let tree = &module.parsed.tree;
        let arguments = tree.list(node, "arguments");
        let callback = (arguments.len() == 1)
            .then(|| arguments.first().copied().flatten())
            .flatten()
            .map(|argument| tree.inner(argument))
            .filter(|&callback| tree.is_function(callback));
        let callback = callback?;
        let effect = normalizer.lifecycle_effects(callback, timing, source.mocks)?;
        let key = initial_setup(normalizer, callback, timing);
        let hook = source.declaration(&site, self, key)?;
        let identity = effect.identity(timing, module.path)?;
        let resets = ResetEffect::qualify(module.path, effect.resets);
        Some(LifecycleHook {
            hook,
            effect: identity,
            resets,
        })
    }

    /// Transport only uses reached by this invocation's selected test callbacks.
    fn mock_uses(
        module: Module<'_>,
        frame: &Frame,
        mocks: &inventory::lifecycle::MockEffects,
    ) -> Vec<MockUse> {
        let tree = &module.parsed.tree;
        mocks
            .persistent_uses
            .iter()
            .filter(|(node, _)| {
                frame
                    .sites
                    .iter()
                    .any(|&site| tree.span(site).contains(tree.span(**node)))
            })
            .map(|(_, &symbol)| MockUse {
                module: module.path.to_path_buf(),
                symbol,
            })
            .collect()
    }
}
