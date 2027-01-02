//! Identities: how a binding declared outside the normalized node is named.

use super::{Normalizer, Walk};
use crate::lang::{Declaration, Scopes, SymbolId};
use std::collections::{HashMap, HashSet};

mod declarations;
mod exports;

/// Ends the identity of a binding that holds one object (a function, or a `const` that allocates
/// one): equal declarations are one identity, but each binding is its own object, numbered within
/// a normal form so `a === a` and `a === b` differ.
const OBJECT: &str = ":object";

/// A binding's declaration span, as the identity's own stable discriminator.
fn symbol_span(scopes: &Scopes, symbol: SymbolId) -> u32 {
    scopes.symbol(symbol).span.start
}

impl Normalizer<'_> {
    /// The text an identifier bound to `symbol` is written as.
    pub(super) fn identifier(&mut self, symbol: SymbolId, walk: &mut Walk) -> String {
        if let Some(substitute) = walk.substitutions.get(&symbol) {
            return substitute.clone();
        }
        let structural = walk.structural && (walk.trace || walk.in_type == 0);
        if let Some(value) = self.row_values.get(&symbol) {
            return self.scalar_form(value, structural).unwrap_or_else(|| {
                format!("suite-value:{}:{}", self.path.display(), value.identity())
            });
        }
        if let Some(value) = self.registration_bindings.get(&symbol) {
            return if structural {
                value.shape.clone()
            } else {
                value.form.clone()
            };
        }
        let declared = self.scopes.symbol(symbol).span;
        if walk.root.contains(declared) {
            if walk.names_observed && self.named(symbol) {
                return format!("n:{}", self.scopes.symbol(symbol).name);
            }
            let next = walk.locals.len();
            return format!("${}", walk.locals.entry(symbol).or_insert(next));
        }
        self.external_identifier(symbol, walk)
    }

    /// Renders an outside binding for this walk, recording unread dependencies during discovery.
    fn external_identifier(&mut self, symbol: SymbolId, walk: &mut Walk) -> String {
        let mut identity = match (self.externals.get(&symbol), &mut self.discovering) {
            (Some(known), _) => known.clone(),
            // Listing what a declaration reads: the read is recorded, not followed.
            (None, Some(found)) => {
                found.push(symbol);
                return "?".to_owned();
            }
            (None, None) => self.external(symbol),
        };
        if identity.ends_with(OBJECT) {
            if walk.trace {
                // The trace's policy: named by its declaration alone. The declaration's position
                // disambiguates two bindings whose declarations and uses are identical — which
                // the flat form's per-walk ordinal would have told apart — and is stable across
                // every test of the file, which is all the same-file rules need.
                identity = format!("{identity}@{}", symbol_span(self.scopes, symbol));
            } else {
                let next = walk.objects.len();
                let number = *walk.objects.entry(symbol).or_insert(next);
                identity = format!("{identity}#{number}");
            }
        }
        // Consolidating literal inputs must keep the same outside binding: two helper
        // declarations may have equal text while their source-keyed assertions use different sites.
        if walk.structural && !walk.trace {
            identity = format!("{identity}:binding@{}", symbol_span(self.scopes, symbol));
        }
        // A reader that observes names (`f.name`) tells apart functions that differ only in name.
        if walk.names_observed && self.named(symbol) {
            identity = format!("{identity}:n:{}", self.scopes.symbol(symbol).name);
        }
        identity
    }

    /// Whether `symbol` names a function or class, whose `name` property carries it.
    fn named(&self, symbol: SymbolId) -> bool {
        let tree = self.tree;
        match self.scopes.symbol(symbol).declaration {
            Declaration::Function(_) | Declaration::Class(_) => true,
            Declaration::Variable(declarator) => {
                tree.child(declarator, "init").is_some_and(|init| {
                    matches!(
                        tree.kind(tree.inner(init)),
                        "FunctionExpression" | "ArrowFunctionExpression" | "ClassExpression"
                    )
                })
            }
            _ => false,
        }
    }

    /// Names a binding declared outside the node being normalized by its declaration, not its
    /// value: an import by what the module exports, a module- or suite-level declaration by kind,
    /// name and the normal form of what declares it. Anything else (a parameter, a loop variable, a
    /// binding written while tests register) is named by identity, so it equals only itself.
    ///
    /// The identity depends on the declaration alone, never on which reader asked first: what a
    /// declaration reads is named before it, and a cycle of declarations is named by identity.
    pub fn external(&mut self, symbol: SymbolId) -> String {
        if let Some(known) = self.externals.get(&symbol) {
            return known.clone();
        }
        if self.resolving {
            debug_assert!(false, "a declaration read a binding its listing missed");
            return self.opaque(symbol);
        }
        self.resolving = true;
        self.resolve(symbol);
        self.resolving = false;
        self.externals[&symbol].clone()
    }

    /// The identity of a binding that equals only itself.
    fn opaque(&self, symbol: SymbolId) -> String {
        format!(
            "sym:{}:{}",
            self.path.display(),
            self.scopes.symbol(symbol).span.start
        )
    }

    /// Names `start` and every unnamed declaration it reads, in an order where each is written
    /// after what it reads (Tarjan's strongly connected components, iteratively): each declaration
    /// is written once, on a stack one walk deep, and a component that reads itself is opaque.
    fn resolve(&mut self, start: SymbolId) {
        let mut state = Components::default();
        state.enter(start, self.reads(start));
        while let Some(visit) = state.visits.last_mut() {
            if let Some(&read) = visit.reads.get(visit.next) {
                visit.next += 1;
                let symbol = visit.symbol;
                if self.externals.contains_key(&read) {
                    continue;
                }
                match state.order.get(&read) {
                    Some(&(index, _)) if state.on_open.contains(&read) => {
                        state.lower(symbol, index)
                    }
                    Some(_) => {}
                    None => {
                        let reads = self.reads(read);
                        state.enter(read, reads);
                    }
                }
                continue;
            }
            let Some((component, cyclic)) = state.finish_visit() else {
                continue;
            };
            for member in component {
                state.on_open.remove(&member);
                let identity = if cyclic {
                    self.opaque(member)
                } else {
                    self.named_by_declaration(member)
                };
                self.externals.insert(member, identity);
            }
        }
    }

    /// The outside bindings `symbol`'s declaration reads, unnamed ones in the order its walks meet
    /// them: the walks run with each such read recorded instead of followed.
    fn reads(&mut self, symbol: SymbolId) -> Vec<SymbolId> {
        let saved = self.discovering.replace(Vec::new());
        let nesting = std::mem::take(&mut self.nesting);
        let _ = self.declared(symbol);
        self.nesting = nesting;
        let mut reads = std::mem::replace(&mut self.discovering, saved).unwrap_or_default();
        let mut seen = HashSet::new();
        reads.retain(|read| seen.insert(*read));
        reads
    }

    /// `symbol`'s identity by its declaration, every read already named; its own walks start at
    /// depth zero, whoever asked.
    fn named_by_declaration(&mut self, symbol: SymbolId) -> String {
        let nesting = std::mem::take(&mut self.nesting);
        let named = self.declared(symbol).unwrap_or_else(|| self.opaque(symbol));
        self.nesting = nesting;
        named
    }

    /// Whether a binding is assigned while tests register: outside every callback that runs later.
    pub fn written_while_registering(&self, symbol: SymbolId) -> bool {
        self.scopes
            .symbol(symbol)
            .references
            .iter()
            .any(|reference| reference.write && !self.structure.at_run_time(reference.span))
    }
}

/// A declaration being visited by [`Normalizer::resolve`]: what it reads and how much of that is
/// done.
struct Visit {
    symbol: SymbolId,
    reads: Vec<SymbolId>,
    next: usize,
}

/// The state of Tarjan's algorithm over declarations.
#[derive(Default)]
struct Components {
    /// Each visited declaration's visit index and lowest index reachable.
    order: HashMap<SymbolId, (usize, usize)>,
    /// Declarations visited but not yet in a finished component.
    open: Vec<SymbolId>,
    on_open: HashSet<SymbolId>,
    visits: Vec<Visit>,
}

impl Components {
    /// Starts visiting `symbol`, which reads `reads`.
    fn enter(&mut self, symbol: SymbolId, reads: Vec<SymbolId>) {
        let index = self.order.len();
        self.order.insert(symbol, (index, index));
        self.open.push(symbol);
        self.on_open.insert(symbol);
        self.visits.push(Visit {
            symbol,
            reads,
            next: 0,
        });
    }

    /// Closes the current visit and returns its component once the root of it is reached.
    fn finish_visit(&mut self) -> Option<(Vec<SymbolId>, bool)> {
        let Visit { symbol, reads, .. } = self.visits.pop().unwrap();
        let (index, low) = self.order[&symbol];
        if let Some(parent) = self.visits.last().map(|visit| visit.symbol) {
            self.lower(parent, low);
        }
        if low != index {
            return None;
        }
        let at = self
            .open
            .iter()
            .rposition(|&member| member == symbol)
            .unwrap();
        let component: Vec<SymbolId> = self.open.drain(at..).collect();
        let cyclic = component.len() > 1 || reads.contains(&symbol);
        Some((component, cyclic))
    }

    /// Lowers `symbol`'s lowest reachable index to `index`.
    fn lower(&mut self, symbol: SymbolId, index: usize) {
        let low = &mut self.order.get_mut(&symbol).unwrap().1;
        *low = (*low).min(index);
    }
}

#[cfg(test)]
mod tests;
