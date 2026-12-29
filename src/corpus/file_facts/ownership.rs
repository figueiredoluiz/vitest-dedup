//! Conditional ownership becomes effective only for recorded, reached registrations.

use super::*;

pub(super) struct Input<'a> {
    pub module: runners::Module<'a>,
    pub setting: Setting<'a>,
    pub run: &'a Run,
    pub frame: Option<&'a runners::Frame>,
}

impl Input<'_> {
    /// An explicit invocation confines selected hooks; a completed batch supplies caller scopes.
    pub(super) fn structure(
        &self,
        found: &inventory::Inventory,
        expanded: &runners::Batch,
    ) -> Structure {
        let parsed = self.module.parsed;
        let mut structure = Structure::of(parsed, found);
        let hooks: HashMap<_, _> = found
            .sites
            .iter()
            .filter(|site| matches!(site.kind, SiteKind::Registers(Registers::Hook(_))))
            .map(|site| (site.span.start, site.node))
            .collect();
        let mut placements = Vec::new();
        if let Some(frame) = self.frame {
            for &node in hooks
                .values()
                .filter(|node| frame.registrations.contains(node))
            {
                if let Some(owner) =
                    parsed
                        .tree
                        .collection_owner(node, Some(frame.function), |callback| {
                            structure.suites.contains_key(&callback)
                        })
                {
                    placements.push((node, owner.callbacks.last().copied()));
                }
            }
        }
        if expanded.caller_context.is_some() {
            placements.extend(self.caller_placements(expanded, &structure, &hooks));
        }
        structure.place_hooks(&parsed.tree, &placements);
        structure
    }

    /// Source-relative identity prevents transporting a foreign callback into this tree.
    fn caller_placements(
        &self,
        expanded: &runners::Batch,
        structure: &Structure,
        hooks: &HashMap<u32, NodeId>,
    ) -> Vec<(NodeId, Option<NodeId>)> {
        let mut placements = Vec::new();
        let Some(relative) = self
            .run
            .sources
            .relative(self.module.path, self.setting.root)
        else {
            return placements;
        };
        let tree = &self.module.parsed.tree;
        for call in &expanded.calls {
            let Some(owner) = tree.collection_owner(call.call, None, |callback| {
                structure.suites.contains_key(&callback)
            }) else {
                continue;
            };
            for hook in &call.hooks {
                if hook.hook.path.as_deref() == Some(relative.as_path()) {
                    if let Some(&node) = hooks.get(&hook.hook.span.start_byte) {
                        placements.push((node, owner.callbacks.last().copied()));
                    }
                }
            }
        }
        placements
    }
}
