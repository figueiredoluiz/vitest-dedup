//! Registration and alias fixpoints over the existing owned scope facts.

use super::*;

impl<'s> Module<'s> {
    /// `const t = test`, `const myTest = test.extend({...})`, `const { test } = import.meta.vitest`.
    pub(super) fn collect_aliases(&mut self) {
        loop {
            let before = self.origins.clone();
            let learned_callable_alias = self.collect_alias_pass();
            if self.origins == before && !learned_callable_alias {
                break;
            }
        }
    }

    /// Visit one pass of initialized bindings and record any new callable alias proof.
    fn collect_alias_pass(&mut self) -> bool {
        let tree = self.tree;
        let mut learned_callable_alias = false;
        for (node, id, init) in self.initialized_declarators() {
            let origin = self.value_origin(init);
            if matches!(origin, Some(Origin::Api(_))) {
                self.values.insert(tree.inner(init));
            }
            match tree.kind(id) {
                "Identifier" => {
                    learned_callable_alias |= self.collect_named_alias((node, id, init), origin);
                }
                // A destructured binding holds a member of the wrapper, which may register
                // tests whatever the wrapper registers when called.
                "ObjectPattern" | "ArrayPattern"
                    if matches!(origin, Some(Origin::Wrapper(_) | Origin::Derived(_))) =>
                {
                    for symbol in bound_symbols(tree, &self.parsed.scopes, id) {
                        self.alias(symbol, Origin::Wrapper(Reach::Tasks));
                    }
                }
                "ObjectPattern" if origin == Some(Origin::Namespace) => {
                    self.collect_namespace_aliases(id);
                }
                _ => {}
            }
        }
        learned_callable_alias
    }

    /// Retain one stable named alias and report an additional callable binding proof.
    fn collect_named_alias(
        &mut self,
        nodes: InitializedDeclarator,
        origin: Option<Origin>,
    ) -> bool {
        let (node, id, init) = nodes;
        let tree = self.tree;
        let Some(symbol) = self.declares(id).filter(|s| !self.demoted.contains(s)) else {
            return false;
        };
        if let Some(origin) = origin {
            let origin = self.alias(symbol, origin);
            let callable = matches!(origin, Origin::Api(_))
                && self.parsed.scopes.symbol(symbol).declaration == Declaration::Variable(node)
                && tree.parent(node).is_some_and(|declaration| {
                    tree.text(declaration, "kind") == Some("const")
                        && !tree.flag(declaration, "declare")
                })
                && self.proved_registration_binding(init).is_some();
            let previous = self
                .registration_bindings
                .insert(symbol, RegistrationBinding::Alias(callable.then_some(node)));
            return callable && !matches!(previous, Some(RegistrationBinding::Alias(Some(_))));
        }
        false
    }

    /// Copy framework registration origins through a namespace object binding.
    fn collect_namespace_aliases(&mut self, id: NodeId) {
        let tree = self.tree;
        for property in tree.list(id, "properties").into_iter().flatten() {
            let (Some(key), Some(value)) =
                (property_name(tree, property), tree.child(property, "value"))
            else {
                continue;
            };
            let Some(registers) = self.api(key) else {
                continue;
            };
            if tree.kind(value) == "Identifier" {
                if let Some(symbol) = self.declares(value) {
                    self.alias(symbol, Origin::Api(registers));
                }
            }
        }
    }

    /// Records that `symbol` holds `origin`. A wrapper alias takes the widest reach seen, since a
    /// wrapper's reach only grows while the fixpoint runs. Return the incoming origin after
    /// accounting for writes to the binding.
    fn alias(&mut self, symbol: SymbolId, origin: Origin) -> Origin {
        let origin = match origin {
            _ if self.reassigned(symbol) => Origin::Wrapper(Reach::Tasks),
            origin => origin,
        };
        let entry = self.origins.entry(symbol).or_insert(origin);
        if let (Origin::Wrapper(held), Origin::Wrapper(reach)) = (*entry, origin) {
            *entry = Origin::Wrapper(held.max(reach));
        }
        origin
    }

    /// Every registering call, with wrappers found to a fixpoint: a function whose body holds a
    /// registering call registers when called. Each starts as hooks-only when every registration
    /// in it is a hook or a hooks-only wrapper call; then any whose body is not closed may
    /// register tests, which may open the wrappers calling it, until none changes.
    pub(super) fn registrations(&mut self) -> Vec<Found> {
        while self.propagate_registrations() {}
        loop {
            let open = self.open_hook_wrappers();
            for symbol in &open {
                self.wrappers.insert(*symbol, Reach::Tasks);
            }
            let aliases = self.origins.clone();
            self.collect_aliases();
            if open.is_empty() && self.origins == aliases {
                return self.scan();
            }
        }
    }

    /// One pass of the registration fixpoint, returning whether any reachable proof changed.
    fn propagate_registrations(&mut self) -> bool {
        let found = self.scan();
        let reaches = ReachIndex::new(found.iter().map(|(_, span, kind, ..)| (*span, *kind)));
        let before = self.wrappers.clone();
        // A new returner can make its callers return the API without changing a wrapper.
        let returners = self.returners.len();
        // Vitest calls a suite factory with its `test` API, so a call through a parameter of a
        // suite callback may register tests the inventory cannot attribute.
        for symbol in self.suite_parameters(&found) {
            self.wrappers.insert(symbol, Reach::Tasks);
        }
        for (function, symbols) in self.functions() {
            let Some(reach) = reaches.within(self.tree.span(function)) else {
                continue;
            };
            for symbol in symbols {
                let held = self.wrappers.entry(symbol).or_insert(reach);
                *held = (*held).max(reach);
            }
        }
        // What a call of a function returning a registration value returns may register. A
        // wrapper's result already may, so one keeps the reach of its own call.
        for symbol in self.returns_registration() {
            self.wrappers.entry(symbol).or_insert(Reach::Tasks);
            self.returners.insert(symbol);
        }
        let aliases = self.origins.clone();
        self.collect_aliases();
        self.wrappers != before || self.origins != aliases || self.returners.len() != returners
    }

    /// Hooks-only wrappers that may also register tasks.
    fn open_hook_wrappers(&self) -> Vec<SymbolId> {
        self.functions()
            .into_iter()
            .filter(|(function, symbols)| {
                symbols
                    .iter()
                    .any(|symbol| self.wrappers.get(symbol) == Some(&Reach::Hooks))
                    && (!self.closed(*function)
                        || symbols.iter().any(|&symbol| self.reassigned(symbol)))
            })
            .flat_map(|(_, symbols)| symbols)
            .collect()
    }

    /// The bindings the parameters of a suite's callback declare. A table's callback (`.each`,
    /// `.for`) receives a row, not the API, so its parameters are not among them.
    fn suite_parameters(&self, found: &[Found]) -> Vec<SymbolId> {
        let tree = self.tree;
        found
            .iter()
            .filter(|(_, _, kind, chain, ..)| {
                *kind == SiteKind::Registers(Registers::Suite)
                    && !chain.iter().any(|step| {
                        matches!(
                            self.setting.dialect.chain_member(step),
                            Some(Chain::Table(_))
                        )
                    })
            })
            .filter_map(|(node, ..)| {
                let callback = tree.inner(tree.list(*node, "arguments").last().copied().flatten()?);
                tree.is_function(callback).then_some(callback)
            })
            .flat_map(|callback| tree.list(callback, "params").into_iter().flatten())
            .flat_map(|param| bound_symbols(tree, &self.parsed.scopes, param))
            .collect()
    }

    /// Every read of a registration function: of a binding that holds one, and, when free names
    /// are the API, of a free name the dialect registers with.
    pub(super) fn registration_reads(&self) -> impl Iterator<Item = NodeId> + '_ {
        let tree = self.tree;
        let scopes = &self.parsed.scopes;
        let bound = self
            .origins
            .keys()
            .chain(self.wrappers.keys())
            .flat_map(|&symbol| scopes.symbol(symbol).references.iter())
            .filter_map(|reference| reference.node);
        let free = tree.nodes().filter(move |&node| {
            self.setting.globals
                && tree.kind(node) == "Identifier"
                && scopes.is_global_at(tree.span(node).start)
                && tree
                    .text(node, "name")
                    .is_some_and(|name| self.setting.dialect.registration(name).is_some())
        });
        // A name in a type position is erased: it neither reads nor replaces the receiver.
        bound.chain(free).filter(|&read| !self.type_name(read))
    }

    /// The symbols of functions whose returned value may hold a registration value: a read of one,
    /// still a registration value after its member and call steps, within a `return` argument or
    /// an arrow's expression body and no nested function, and reachable. Type positions are erased.
    fn returns_registration(&self) -> Vec<SymbolId> {
        let tree = self.tree;
        let mut symbols = Vec::new();
        for read in self.registration_reads() {
            let mut value = read;
            while let Some(parent) = tree.parent(value) {
                if !matches!(
                    value_role(tree, parent, value),
                    ValueRole::Transparent
                        | ValueRole::TypeAssertion
                        | ValueRole::Instantiation
                        | ValueRole::Callee(_)
                ) {
                    break;
                }
                value = parent;
            }
            let Some(function) = self.containing_return(value) else {
                continue;
            };
            if self.unreachable(read) || !self.holds_api(value) {
                continue;
            }
            symbols.extend(
                tree.child(function, "id")
                    .and_then(|id| self.declares(id))
                    .into_iter()
                    .chain(self.declarator_symbol(function)),
            );
        }
        symbols
    }

    /// The nearest function returning the value through its admitted expression path.
    fn containing_return(&self, value: NodeId) -> Option<NodeId> {
        let tree = self.tree;
        let mut inner = value;
        tree.ancestors(value)
            .find_map(|outer| {
                let found = if tree.kind(outer) == "ReturnStatement" {
                    tree.ancestors(outer).find(|&node| tree.is_function(node))
                } else if tree.is_function(outer) {
                    (tree.child(outer, "body") == Some(inner)
                        && tree.kind(inner) != "BlockStatement")
                        .then_some(outer)
                } else {
                    None
                };
                let stop = found.is_some()
                    || tree.is_function(outer)
                    || !self.may_evaluate_to(outer, inner);
                inner = outer;
                stop.then_some(found)
            })
            .flatten()
    }

    /// Whether `outer`'s value may be, or hold, its child `inner`'s value. Operators that consume a
    /// value (`typeof`, comparison, a call argument, a template, `+=`) and type positions do not.
    fn may_evaluate_to(&self, outer: NodeId, inner: NodeId) -> bool {
        matches!(
            value_role(self.tree, outer, inner),
            ValueRole::Transparent
                | ValueRole::TypeAssertion
                | ValueRole::Instantiation
                | ValueRole::Result
                | ValueRole::Contained
                | ValueRole::LogicalLeft("||" | "??")
        )
    }

    /// Every function of the module with the symbols naming it: its own name and the `const` it
    /// alone initializes (`const run = function inner() {}` is called as either).
    fn functions(&self) -> Vec<(NodeId, Vec<SymbolId>)> {
        let tree = self.tree;
        tree.nodes()
            .filter(|&node| tree.is_function(node))
            .map(|node| {
                let own = tree.child(node, "id").and_then(|id| self.declares(id));
                let symbols = own
                    .into_iter()
                    .chain(self.declarator_symbol(node))
                    .collect();
                (node, symbols)
            })
            .collect()
    }

    /// The bodies of this module's wrappers.
    pub(super) fn wrapper_bodies(&self) -> Vec<Span> {
        self.functions()
            .into_iter()
            .filter(|(_, symbols)| {
                symbols
                    .iter()
                    .any(|symbol| self.wrappers.contains_key(symbol))
            })
            .map(|(function, _)| self.tree.span(function))
            .collect()
    }

    /// The `const` a function expression initializes, when it is the whole initializer.
    fn declarator_symbol(&self, function: NodeId) -> Option<SymbolId> {
        let tree = self.tree;
        let parent = tree.outer_parent(function)?;
        if tree.kind(parent) != "VariableDeclarator" {
            return None;
        }
        let id = tree.child(parent, "id")?;
        (tree.kind(id) == "Identifier").then(|| self.declares(id))?
    }
}
