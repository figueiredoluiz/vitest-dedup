//! Conditional collection ownership from recorded callback boundaries.

use super::{NodeId, Tree};

/// A registration's owner if it executes within the supplied collection boundary.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct CollectionOwner {
    /// An explicitly authorized invocation, or the file root.
    pub root: Option<NodeId>,
    /// Recorded collection callbacks, ordered outermost first within that root.
    pub callbacks: Vec<NodeId>,
}

impl Tree {
    /// Every enclosing function must be recorded or be the explicitly supplied invocation root.
    /// This proves neither execution nor activation; unknown functions and class bodies refuse.
    pub(crate) fn collection_owner(
        &self,
        node: NodeId,
        root: Option<NodeId>,
        recorded: impl Fn(NodeId) -> bool,
    ) -> Option<CollectionOwner> {
        let mut callbacks = Vec::new();
        for ancestor in self.ancestors(node) {
            #[cfg(test)]
            super::OWNER_ANCESTOR_STEPS.with(|steps| steps.set(steps.get() + 1));
            if Some(ancestor) == root {
                callbacks.reverse();
                return Some(CollectionOwner { root, callbacks });
            }
            if self.kind(ancestor) == "ClassBody" {
                return None;
            }
            if self.is_function(ancestor) {
                if !recorded(ancestor) {
                    return None;
                }
                callbacks.push(ancestor);
            }
        }
        if root.is_some() {
            return None;
        }
        callbacks.reverse();
        Some(CollectionOwner { root, callbacks })
    }
}
