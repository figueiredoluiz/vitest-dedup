//! Normalized per-test setup effects for one invocation.

use super::*;

#[derive(Clone, Copy)]
struct HookSource<'a> {
    module: Module<'a>,
    relative: &'a Path,
    lines: &'a OnceCell<Lines>,
}

struct HookSite {
    node: NodeId,
    timing: crate::framework::HookTiming,
}

impl Planner<'_> {
    pub(super) fn normalize_hooks(
        &mut self,
        location: &Location<'_>,
        live: &LiveFrame,
        run: &Run,
    ) -> Option<(HashMap<NodeId, Hook>, bool)> {
        let Location {
            module,
            relative,
            steps,
            hooks,
        } = *location;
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
        let mut normalized_hooks = HashMap::new();
        let lines = OnceCell::new();
        let source = HookSource {
            module,
            relative,
            lines: &lines,
        };
        for step in steps {
            let inventory::runners::Step::Registration(node, Registers::Hook(timing)) = step else {
                continue;
            };
            let site = HookSite {
                node: *node,
                timing: *timing,
            };
            let hook = self.hook(source, site, &mut hook_normalizer)?;
            normalized_hooks.insert(*node, hook);
        }
        drop(lines);
        let scheduled: Vec<_> = frame.sites.iter().chain(hooks).copied().collect();
        let scheduling_safe = hook_normalizer.runner_scheduling_safe(&scheduled);
        Some((normalized_hooks, scheduling_safe))
    }

    /// Read an imported hook's body under the invocation bindings. A runner with an opaque hook
    /// stays unexpanded: the ordinary test rules do not model that hook's setup semantics.
    fn hook(
        &mut self,
        source: HookSource<'_>,
        site: HookSite,
        normalizer: &mut Normalizer<'_>,
    ) -> Option<Hook> {
        let HookSite { node, timing } = site;
        // Only per-test setup establishes the same starting state for every test. Teardown
        // writes can distinguish the first execution from later ones despite being idempotent.
        if timing != crate::framework::HookTiming::BeforeEach {
            return None;
        }
        let HookSource {
            module,
            relative,
            lines,
        } = source;
        let tree = &module.parsed.tree;
        let arguments = tree.list(node, "arguments");
        let callback = (arguments.len() == 1)
            .then(|| arguments.first().copied().flatten())
            .flatten()
            .map(|argument| tree.inner(argument))
            .filter(|&callback| tree.is_function(callback));
        let key = callback.and_then(|callback| normalizer.hook_effects(callback))?;
        let lines = lines.get_or_init(|| Lines::new(module.source));
        let position = |offset| {
            let (line, column) = lines.position(module.source, offset);
            Position { line, column }
        };
        Some(Hook {
            path: Some(relative.to_path_buf()),
            registration_files: vec![self.owner.clone()],
            span: Span {
                start: position(tree.span(node).start),
                end: position(tree.span(node).end),
                start_byte: tree.span(node).start,
                end_byte: tree.span(node).end,
            },
            timing,
            label: self
                .setting
                .dialect
                .registrations
                .iter()
                .find(|entry| entry.registers == Registers::Hook(timing))?
                .canonical,
            scope: None,
            // Symbol IDs are local to this parsed module. The module path makes two helpers'
            // otherwise equal lexical IDs distinct without weakening comparisons within one helper.
            key: Some(format!("{}\u{0}{key}", module.path.display())),
        })
    }
}
