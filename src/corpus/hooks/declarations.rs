//! Places known hook declarations and assembles their ordered lifecycle chains.

use super::{uncertain, Expansions, Hook, Input};
use crate::corpus::{runners::ImportedHook, TestCase};
use crate::framework::{HookTiming, Registers};
use crate::inventory::{Site, SiteKind};
use crate::lang::{CollectionOwner, Lines, NodeId, Tree};
use crate::model::{Position, Span};
use crate::normal::Normalizer;
use std::collections::{BTreeSet, HashMap, HashSet};

/// A direct call can witness a lifecycle only if the ordinary test at its span does.
pub(super) fn witnessing_calls<'a>(
    sites: &'a [Site],
    tests: &[TestCase],
) -> impl Iterator<Item = NodeId> + 'a {
    let eligible: BTreeSet<_> = tests
        .iter()
        .filter(|test| test.witnesses_hooks())
        .map(|test| test.span.start_byte)
        .collect();
    sites
        .iter()
        .filter(move |site| {
            site.kind == SiteKind::Registers(Registers::Test)
                && site.chain.is_empty()
                && !uncertain(site)
                && eligible.contains(&site.span.start)
        })
        .map(|site| site.node)
}

/// Stable indices of declarations and their per-scope execution order.
#[derive(Default)]
pub(super) struct Declarations {
    pub hooks: Vec<Hook>,
    by_scope: HashMap<Option<NodeId>, Vec<(u32, usize)>>,
}

impl Declarations {
    /// Retains declarations in local-then-imported order and orders each scope by caller position.
    pub(super) fn collect(
        input: &Input<'_>,
        dead: &HashSet<NodeId>,
        normalizer: &mut Normalizer<'_>,
        expansions: &Expansions<'_>,
    ) -> Self {
        let placement = Placement {
            input,
            dead,
            lines: Lines::new(input.source),
            scopes: input
                .found
                .sites
                .iter()
                .filter_map(|site| {
                    Some((
                        site.node,
                        owner(input, site.node)?.callbacks.last().copied(),
                    ))
                })
                .collect(),
            scheduling_safe: expansions.scheduling_safe,
        };
        let mut declarations = Self::default();
        for site in &input.found.sites {
            let SiteKind::Registers(Registers::Hook(timing)) = site.kind else {
                continue;
            };
            if let Some((scope, hook)) = placement.local(site, timing, normalizer) {
                declarations.push(hook, scope, site.span.start);
            }
        }
        for imported in expansions.hooks {
            let (scope, hook) = placement.imported(imported, normalizer);
            declarations.push(hook, scope, input.parsed.tree.span(imported.call).start);
        }
        for entries in declarations.by_scope.values_mut() {
            entries.sort_by_key(|(order, _)| *order);
        }
        declarations
    }

    /// Indexes a declaration by the point where it registers in the caller.
    fn push(&mut self, hook: Hook, scope: Option<NodeId>, order: u32) {
        let index = self.hooks.len();
        self.hooks.push(hook);
        self.by_scope.entry(scope).or_default().push((order, index));
    }

    /// Builds each supported chain once per distinct scope path and deduplicates the chains.
    pub(super) fn chains(
        &self,
        calls: impl Iterator<Item = NodeId>,
        input: &Input<'_>,
    ) -> Vec<Vec<usize>> {
        let mut chains = BTreeSet::new();
        let mut paths = BTreeSet::new();
        for call in calls {
            let owner = owner(input, call).expect("eligible registration has a closed scope");
            let path: Vec<_> = std::iter::once(owner.root)
                .chain(owner.callbacks.iter().copied().map(Some))
                .collect();
            if !paths.insert(path.clone()) {
                continue;
            }
            if let Some(chain) = self.chain(&path) {
                chains.insert(chain);
            }
        }
        chains.into_iter().collect()
    }

    /// Retains chains with two or more declarations and only supported lifecycle phases.
    fn chain(&self, path: &[Option<NodeId>]) -> Option<Vec<usize>> {
        let mut chain = Vec::new();
        for scope in path {
            chain.extend(
                self.by_scope
                    .get(scope)
                    .into_iter()
                    .flatten()
                    .map(|(_, index)| *index),
            );
        }
        if chain.iter().any(|&index| {
            !matches!(
                self.hooks[index].timing,
                HookTiming::BeforeEach
                    | HookTiming::AfterEach
                    | HookTiming::BeforeAll
                    | HookTiming::AfterAll
            )
        }) {
            return None;
        }
        (chain.len() >= 2).then_some(chain)
    }
}

/// Source positions, suite scopes and scheduling evidence shared by hook declarations.
struct Placement<'a, 'source> {
    input: &'a Input<'source>,
    dead: &'a HashSet<NodeId>,
    scopes: HashMap<NodeId, Option<NodeId>>,
    lines: Lines,
    scheduling_safe: bool,
}

impl Placement<'_, '_> {
    /// Places a local hook unless a proved empty table prevents registration.
    fn local(
        &self,
        site: &Site,
        timing: HookTiming,
        normalizer: &mut Normalizer<'_>,
    ) -> Option<(Option<NodeId>, Hook)> {
        let &scope = self.scopes.get(&site.node)?;
        if owner(self.input, site.node).is_some_and(|owner| {
            owner
                .callbacks
                .iter()
                .any(|scope| self.dead.contains(scope))
        }) {
            return None;
        }
        let key = effect_key(&self.input.parsed.tree, site, normalizer)
            .filter(|_| self.scheduling_safe && normalizer.hook_scheduling_safe(scope));
        let label = self
            .input
            .dialect
            .registrations
            .iter()
            .find(|entry| entry.registers == Registers::Hook(timing))
            .expect("inventoried hook belongs to dialect")
            .canonical;
        let hook = Hook {
            path: None,
            registration_files: Vec::new(),
            span: Span {
                start: self.position(site.span.start),
                end: self.position(site.span.end),
                start_byte: site.span.start,
                end_byte: site.span.end,
            },
            timing,
            label,
            scope: scope.map(|node| self.input.parsed.tree.span(node).start),
            key,
        };
        Some((scope, hook))
    }

    /// Retains the helper location but places its imported declaration in the caller's scope.
    fn imported(
        &self,
        imported: &ImportedHook,
        normalizer: &mut Normalizer<'_>,
    ) -> (Option<NodeId>, Hook) {
        let &scope = self
            .scopes
            .get(&imported.call)
            .expect("admitted hook call has a caller scope");
        let mut hook = imported.hook.clone();
        if !self.scheduling_safe || !normalizer.hook_scheduling_safe(scope) {
            hook.key = None;
        }
        hook.scope = scope.map(|node| self.input.parsed.tree.span(node).start);
        (scope, hook)
    }

    /// Converts a source offset to report coordinates.
    fn position(&self, offset: u32) -> Position {
        let (line, column) = self.lines.position(self.input.source, offset);
        Position { line, column }
    }
}

/// Inventory supplies suite identity; method spelling supplies no callback authority.
fn owner(input: &Input<'_>, node: NodeId) -> Option<CollectionOwner> {
    input.parsed.tree.collection_owner(node, None, |callback| {
        input.structure.suites.contains_key(&callback)
    })
}

/// Only a bare hook with exactly one inline callback can carry a proved effect key.
fn effect_key(tree: &Tree, site: &Site, normalizer: &mut Normalizer<'_>) -> Option<String> {
    let arguments = tree.list(site.node, "arguments");
    if arguments.len() == 1 && site.chain.is_empty() {
        arguments
            .first()
            .copied()
            .flatten()
            .map(|arg| tree.inner(arg))
            .filter(|&node| tree.is_function(node))
            .and_then(|node| normalizer.hook_effects(node))
    } else {
        None
    }
}
