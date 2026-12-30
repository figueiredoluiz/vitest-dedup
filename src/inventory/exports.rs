//! The owned summary of a module's exported registration values and load facts.

use super::{ConditionalLoad, Reach};
use crate::framework::Registers;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

/// What an export of a module holds, for the modules importing it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Export {
    /// The API's namespace, which nothing replaces.
    Namespace,
    /// A registration function the API's module exports, re-exported as it is.
    Api {
        /// The registration category exposed by the binding.
        registers: Registers,
        /// Its terminal dialect API module, borrowed from immutable dialect data.
        module: &'static str,
        /// Its terminal export name, retained through renamed barrel exports.
        name: &'static str,
    },
    /// A framework registration value exported through a local alias or builder.
    Derived(Registers),
    /// A function or value that may register when called.
    Wrapper(Reach),
    /// A stable sequence-selected fixture builder, usable through an isolated module chain.
    StoredSequenceBuilder,
    /// An eager task registration effect, stored under an internal load key.
    EagerLoad,
}

/// A module's named exports and separate proofs about its evaluation.
#[derive(Clone, Debug, Default)]
pub(super) struct ModuleExports {
    /// Immutable after collection so each lookup can borrow the retained name table.
    pub(super) names: Arc<HashMap<String, Export>>,
    pub(super) conditional: ConditionalLoad,
    pub(super) load_events: LoadEvents,
    /// The module and its runtime loads keep framework receiver uses tracked.
    pub(super) receivers_tracked: bool,
    /// This module and its static runtime dependencies are proved safe to evaluate.
    pub(super) safe_dependency: bool,
}

/// The complete producers evaluated by an admitted load, when the proof can retain them all.
#[derive(Clone, Debug, Default)]
pub(super) enum LoadEvents {
    #[default]
    Opaque,
    Empty,
    Known(Arc<[PathBuf]>),
}

impl LoadEvents {
    /// Expose the proved identities, including a proof of no contributions.
    pub(super) fn paths(&self) -> Option<&[PathBuf]> {
        match self {
            Self::Opaque => None,
            Self::Empty => Some(&[]),
            Self::Known(paths) => Some(paths),
        }
    }
}

impl Export {
    /// A later star needs the same proven terminal binding, not merely the same reach.
    pub(super) fn through_star(self, prior: Option<Self>, first: bool, spelled: bool) -> Self {
        match self {
            Self::Wrapper(_) | Self::EagerLoad => self,
            _ if !spelled
                && (first || (matches!(self, Self::Api { .. }) && prior == Some(self))) =>
            {
                self
            }
            _ => Self::Wrapper(Reach::Tasks),
        }
    }

    /// What a name holds when it is reached twice: the widest reach of two wrappers, and anything
    /// else that disagrees may be either.
    pub(super) fn widest(self, other: Self) -> Self {
        match (self, other) {
            (Self::Wrapper(left), Self::Wrapper(right)) => Self::Wrapper(left.max(right)),
            (Self::EagerLoad, _) | (_, Self::EagerLoad) => Self::EagerLoad,
            (Self::StoredSequenceBuilder, other) | (other, Self::StoredSequenceBuilder) => other,
            (left, right) if left == right => left,
            _ => Self::Wrapper(Reach::Tasks),
        }
    }
}

impl crate::memory::HeapBytes for Export {
    /// Cached registration reach is inline; exhaustively account for every export kind.
    fn heap_bytes(&self) -> usize {
        match self {
            Self::Namespace | Self::StoredSequenceBuilder | Self::EagerLoad => 0,
            Self::Api { registers, .. } | Self::Derived(registers) => registers.heap_bytes(),
            Self::Wrapper(Reach::Hook | Reach::Hooks | Reach::Tasks) => 0,
        }
    }
}

impl crate::memory::HeapBytes for ModuleExports {
    /// Charge the export table, providers, and shared allocations in full per retained summary.
    fn heap_bytes(&self) -> usize {
        let load_bytes = match &self.load_events {
            LoadEvents::Known(events) => events.iter().fold(
                std::mem::size_of_val(events.as_ref())
                    .saturating_add(2 * std::mem::size_of::<usize>()),
                |bytes, path| bytes.saturating_add(path.heap_bytes()),
            ),
            LoadEvents::Empty | LoadEvents::Opaque => 0,
        };
        self.names
            .heap_bytes()
            .saturating_add(std::mem::size_of_val(self.names.as_ref()))
            .saturating_add(2 * std::mem::size_of::<usize>())
            .saturating_add(self.conditional.heap_bytes())
            .saturating_add(load_bytes)
    }
}
