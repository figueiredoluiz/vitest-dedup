//! Effective same-module hook placement after a completed collection proof.

use crate::lang::{NodeId, Span, Tree};
use crate::normal::{Registration, Structure};
use std::collections::HashMap;

impl Structure {
    /// One callback can run under several proved owners; scheduling preserves every placement.
    pub(super) fn hook_scopes(&self) -> HashMap<Span, Vec<Option<Span>>> {
        let mut scopes = HashMap::<Span, Vec<Option<Span>>>::new();
        for hook in &self.hooks {
            scopes.entry(hook.span).or_default().push(hook.scope);
        }
        scopes
    }

    /// Project only admitted local callbacks; foreign tree identities never enter this structure.
    pub(crate) fn place_hooks(&mut self, tree: &Tree, placements: &[(NodeId, Option<NodeId>)]) {
        let mut scopes = HashMap::<NodeId, Vec<Option<NodeId>>>::new();
        for &(hook, scope) in placements {
            if let [Some(callback)] = tree.list(hook, "arguments").as_slice() {
                scopes.entry(tree.inner(*callback)).or_default().push(scope);
            }
        }
        self.hooks = self
            .hooks
            .iter()
            .flat_map(|hook| {
                let Some(owners) = scopes.get(&hook.callback) else {
                    return vec![*hook];
                };
                owners
                    .iter()
                    .map(|scope| {
                        let scope = scope.map(|node| tree.span(node));
                        crate::normal::HookBody {
                            scope,
                            unconditional: true,
                            registered: Registration {
                                function: scope,
                                in_suite: true,
                                unconditional: true,
                            },
                            ..*hook
                        }
                    })
                    .collect()
            })
            .collect();
    }
}
