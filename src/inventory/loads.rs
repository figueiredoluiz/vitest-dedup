//! Conditional registration providers retained by a module's owned AST proof.

use std::collections::BTreeMap;

/// The most distinct providers one state keeps. A dependency graph that reaches more is not
/// reconciled provider by provider: it withholds and reports.
pub(super) const MAX_TRACKED_PROVIDERS: usize = 256;

/// Conditional registration state carried across static project dependencies.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) enum ConditionalLoad {
    /// No proved conditional registration provider reached.
    #[default]
    None,
    /// Exactly one proved conditional registration provider reached, named by the digest of
    /// the provider module's path: a module registry evaluates a helper once, so the same
    /// helper reached through two imports or two barrels is one provider.
    One {
        /// Reached only through runtime namespace re-exports, which forward no load of their
        /// own. A path that forwards the provider's load instead (a direct import, a named
        /// re-export or a plain star) already records it where that import stands, so any such
        /// path clears this.
        through_namespace: bool,
        /// [`crate::normal::digest`] of the provider module's path.
        provider: u64,
    },
    /// Distinct providers reached, each with whether it stands behind no load recorded here.
    /// How many tests they register together is not read.
    Multiple {
        providers: BTreeMap<u64, bool>,
        /// More distinct providers were reached than are kept: one of them may stand behind no
        /// recorded load, so the state withholds and reports.
        overflowing: bool,
    },
}

impl ConditionalLoad {
    /// Fold another dependency state into this one. One provider reached twice is still one
    /// provider, and stands behind no recorded load only while no path records it, whatever the
    /// order of the statements that reach it; two different providers withhold. Each provider
    /// reached costs one step of an ordered map that holds at most [`MAX_TRACKED_PROVIDERS`].
    pub(super) fn absorb(&mut self, other: &Self) {
        match (&mut *self, other) {
            (_, Self::None) => {}
            (Self::None, state) => *self = state.clone(),
            (
                Self::One {
                    through_namespace,
                    provider,
                },
                Self::One {
                    through_namespace: other_through_namespace,
                    provider: other_provider,
                },
            ) if *provider == *other_provider => *through_namespace &= *other_through_namespace,
            (
                state,
                Self::One {
                    through_namespace,
                    provider,
                },
            ) => {
                let (providers, overflowing) = state.map();
                fold(providers, overflowing, *provider, *through_namespace);
            }
            (
                state,
                Self::Multiple {
                    providers: others,
                    overflowing: overflow,
                },
            ) => {
                let (providers, overflowing) = state.map();
                for (provider, unrecorded) in others {
                    fold(providers, overflowing, *provider, *unrecorded);
                }
                // What the other state stopped keeping stands behind no recorded load here too.
                *overflowing |= *overflow;
            }
        }
    }

    /// This state as the map of the providers it reaches and whether it stopped keeping any, a
    /// single provider included.
    ///
    /// The callers arrive with a state that is not [`Self::None`].
    fn map(&mut self) -> (&mut BTreeMap<u64, bool>, &mut bool) {
        if let Self::One {
            through_namespace,
            provider,
        } = *self
        {
            *self = Self::Multiple {
                providers: BTreeMap::from([(provider, through_namespace)]),
                overflowing: false,
            };
        }
        match self {
            Self::Multiple {
                providers,
                overflowing,
            } => (providers, overflowing),
            _ => unreachable!("a state past `None` holds one provider or a map"),
        }
    }

    /// Whether distinct providers are reached.
    pub(super) fn is_multiple(&self) -> bool {
        matches!(self, Self::Multiple { .. })
    }

    /// Whether distinct providers are reached and at least one stands behind no load recorded
    /// here, or more were reached than are kept.
    pub(super) fn withholds_unrecorded(&self) -> bool {
        match self {
            Self::Multiple {
                providers,
                overflowing,
            } => *overflowing || providers.values().any(|held| *held),
            _ => false,
        }
    }

    /// Whether exactly one proved provider is reached only through runtime namespace
    /// re-exports, regardless of which helper module it names.
    pub(super) fn is_single_provider_through_namespace(&self) -> bool {
        matches!(
            self,
            Self::One {
                through_namespace: true,
                ..
            }
        )
    }

    /// Mark what was reached as standing behind no load here: a runtime namespace re-export
    /// forwards none, so whatever recorded a provider inside the dependency does not reach the
    /// module importing it.
    pub(super) fn through_namespace(&self) -> Self {
        match self {
            Self::One { provider, .. } => Self::One {
                through_namespace: true,
                provider: *provider,
            },
            Self::Multiple {
                providers,
                overflowing,
            } => Self::Multiple {
                providers: providers.keys().map(|provider| (*provider, true)).collect(),
                overflowing: *overflowing,
            },
            Self::None => Self::None,
        }
    }
}

/// Record where one more provider stands: behind no recorded load unless every path that
/// reached it here records one. A provider past [`MAX_TRACKED_PROVIDERS`] is not kept.
fn fold(
    providers: &mut BTreeMap<u64, bool>,
    overflowing: &mut bool,
    provider: u64,
    unrecorded: bool,
) {
    if providers.len() >= MAX_TRACKED_PROVIDERS && !providers.contains_key(&provider) {
        *overflowing = true;
        return;
    }
    providers
        .entry(provider)
        .and_modify(|held| *held &= unrecorded)
        .or_insert(unrecorded);
}

impl crate::memory::HeapBytes for ConditionalLoad {
    /// One provider is inline. An ordered map keeps at most eleven entries to a node with their
    /// keys, edges and parent link, and is never less than half full: six words an entry covers
    /// it. Its root node alone is fourteen words, whatever it holds.
    fn heap_bytes(&self) -> usize {
        match self {
            Self::Multiple { providers, .. } => providers
                .len()
                .saturating_mul(6)
                .max(14)
                .saturating_mul(std::mem::size_of::<usize>()),
            _ => 0,
        }
    }
}
