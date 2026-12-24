//! Stable origins and tracked uses of framework mock receivers.

use super::*;

/// Stable receivers used to classify mock calls in a module.
#[derive(Default)]
pub(super) struct MockNamespaces {
    /// Bindings of the mocking value, including its constant aliases.
    values: HashMap<SymbolId, bool>,
    /// Namespace imports used as the receiver of a mocking member.
    modules: HashMap<SymbolId, bool>,
}

impl MockNamespaces {
    /// Read an existing proof, or reserve a false entry to prevent cycles in the active walk.
    fn reserve_value(&mut self, symbol: SymbolId) -> Option<bool> {
        match self.values.entry(symbol) {
            std::collections::hash_map::Entry::Occupied(entry) => Some(*entry.get()),
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(false);
                None
            }
        }
    }
}

impl<'s> Module<'s> {
    /// Whether `node` is a stable binding of the framework's mocking namespace.
    pub(super) fn mocking_namespace(&self, node: NodeId) -> bool {
        let mut cache = self.mock_namespaces.borrow_mut();
        let mut visited = Vec::new();
        let origin = self.follow_mocking_aliases(node, &mut cache, &mut visited);
        if origin {
            cache
                .values
                .extend(visited.into_iter().map(|symbol| (symbol, true)));
        }
        origin
    }

    /// Resolve a mock receiver and reserve each new value-cache entry while following its aliases.
    fn follow_mocking_aliases(
        &self,
        node: NodeId,
        cache: &mut MockNamespaces,
        visited: &mut Vec<SymbolId>,
    ) -> bool {
        let tree = self.tree;
        let mut receiver = tree.inner(node);
        loop {
            if tree.kind(receiver) != "Identifier" {
                return self.mocking_namespace_member(receiver, cache);
            }
            let Some(symbol) = self.read(receiver) else {
                return self.global_mocking_namespace(receiver);
            };
            let declaration = &self.parsed.scopes.symbol(symbol).declaration;
            if let Declaration::Import {
                imported: Imported::Namespace,
                ..
            } = declaration
            {
                return false;
            }
            if let Some(origin) = cache.reserve_value(symbol) {
                return origin;
            }
            #[cfg(test)]
            MOCK_BINDINGS.with(|bindings| bindings.set(bindings.get() + 1));
            if self.reassigned(symbol) {
                return false;
            }
            visited.push(symbol);
            match declaration {
                Declaration::Import {
                    import,
                    specifier,
                    imported: Imported::Named(name),
                } => return self.runtime_mocking_import(*import, *specifier, name),
                Declaration::Variable(declarator) => {
                    let Some(init) = self.mocking_alias_initializer(*declarator) else {
                        return false;
                    };
                    receiver = tree.inner(init);
                }
                _ => return false,
            }
        }
    }

    /// Resolve a static mocking member of a runtime framework namespace import.
    fn mocking_namespace_member(&self, receiver: NodeId, cache: &mut MockNamespaces) -> bool {
        let tree = self.tree;
        tree.kind(receiver) == "MemberExpression"
            && member_name(tree, receiver).is_some_and(|name| {
                self.setting.dialect.namespace(name) == self.setting.dialect.mocking_namespace
            })
            && tree
                .child(receiver, "object")
                .is_some_and(|object| self.vitest_module_namespace(object, cache))
    }

    /// Resolve a free mocking identifier under globals when no global-object write replaced it.
    fn global_mocking_namespace(&self, receiver: NodeId) -> bool {
        self.setting.globals
            && self.tree.text(receiver, "name").is_some_and(|name| {
                self.setting.dialect.namespace(name) == self.setting.dialect.mocking_namespace
                    && !self.global_was_rewritten(name)
            })
    }

    /// Find the initializer of a constant alias declared with a plain identifier.
    fn mocking_alias_initializer(&self, declarator: NodeId) -> Option<NodeId> {
        let tree = self.tree;
        let declaration = tree.outer_parent(declarator)?;
        if tree.text(declaration, "kind") != Some("const") {
            return None;
        }
        tree.child(declarator, "id")
            .filter(|&id| tree.kind(id) == "Identifier")?;
        tree.child(declarator, "init")
    }

    /// Whether `node` is a namespace import from the framework module.
    fn vitest_module_namespace(&self, node: NodeId, cache: &mut MockNamespaces) -> bool {
        let tree = self.tree;
        let node = tree.inner(node);
        if tree.kind(node) != "Identifier" {
            return false;
        }
        let Some(symbol) = self.read(node) else {
            return false;
        };
        let Declaration::Import {
            import,
            specifier,
            imported: Imported::Namespace,
        } = &self.parsed.scopes.symbol(symbol).declaration
        else {
            return false;
        };
        *cache.modules.entry(symbol).or_insert_with(|| {
            #[cfg(test)]
            MOCK_BINDINGS.with(|bindings| bindings.set(bindings.get() + 1));
            self.runtime_api_import(*import, *specifier) && !self.reassigned(symbol)
        })
    }

    /// Whether an import specifier is a runtime import from the configured framework module.
    pub(super) fn runtime_api_import(&self, import: NodeId, specifier: NodeId) -> bool {
        self.tree.text(import, "importKind") != Some("type")
            && self.tree.text(specifier, "importKind") != Some("type")
            && self
                .tree
                .child(import, "source")
                .and_then(|source| self.tree.text(source, "value"))
                .is_some_and(|source| self.setting.dialect.is_api_module(source))
    }

    /// Whether `call` calls a registration function the framework itself binds: a runtime import
    /// of it from an API module, or, under globals, the free name no global-object write replaced.
    /// A local copy of a receiver member (`const register = test.concurrent`) is neither.
    pub(super) fn framework_registration_callee(&self, call: NodeId) -> bool {
        let tree = self.tree;
        let callee = tree.inner(self.callee(call));
        if tree.kind(callee) != "Identifier" {
            return false;
        }
        let dialect = self.setting.dialect;
        let Some(symbol) = self.read(callee) else {
            return self.setting.globals
                && self.parsed.scopes.is_global_at(tree.span(callee).start)
                && tree.text(callee, "name").is_some_and(|name| {
                    dialect.registration(name).is_some() && !self.global_was_rewritten(name)
                });
        };
        matches!(
            &self.parsed.scopes.symbol(symbol).declaration,
            Declaration::Import { import, specifier, imported: Imported::Named(name) }
                if self.runtime_api_import(*import, *specifier)
                    && dialect.registration(name).is_some()
        )
    }

    /// Whether a named runtime import is the framework's mocking namespace.
    fn runtime_mocking_import(&self, import: NodeId, specifier: NodeId, name: &str) -> bool {
        self.runtime_api_import(import, specifier)
            && self.setting.dialect.namespace(name) == self.setting.dialect.mocking_namespace
    }

    /// Whether a write through the global object may have replaced this free global.
    pub(super) fn global_was_rewritten(&self, name: &str) -> bool {
        self.rewritten_globals.contains(&None)
            || self.rewritten_globals.contains(&Some(name.to_owned()))
    }

    /// Check uses of known mocking receivers and their immutable aliases once per binding.
    pub(super) fn mocking_receivers_have_tracked_uses(&self) -> bool {
        let Some(mocking) = self.setting.dialect.mocking_namespace else {
            return true;
        };
        let scopes = &self.parsed.scopes;
        let mut pending: Vec<_> = scopes
            .symbols()
            .filter(|&symbol| {
                matches!(
                    &scopes.symbol(symbol).declaration,
                    Declaration::Import { import, specifier, imported: Imported::Named(name) }
                        if self.runtime_mocking_import(*import, *specifier, name)
                )
            })
            .collect();
        if self.setting.globals && !self.track_global_mocking_reads(mocking, &mut pending) {
            return false;
        }
        let mut seen = HashSet::new();
        while let Some(symbol) = pending.pop() {
            if seen.insert(symbol)
                && scopes
                    .symbol(symbol)
                    .references
                    .iter()
                    .filter_map(|reference| reference.node)
                    .any(|read| !self.track_mocking_receiver_read(read, &mut pending))
            {
                return false;
            }
        }
        true
    }

    /// Follow reads of the free mocking receiver and enqueue their stable aliases.
    fn track_global_mocking_reads(&self, mocking: &str, pending: &mut Vec<SymbolId>) -> bool {
        let tree = self.tree;
        tree.nodes()
            .filter(|&node| {
                tree.kind(node) == "Identifier"
                    && self.parsed.scopes.is_global_at(tree.span(node).start)
                    && tree
                        .text(node, "name")
                        .is_some_and(|name| self.setting.dialect.namespace(name) == Some(mocking))
            })
            .all(|read| self.track_mocking_receiver_read(read, pending))
    }

    /// Follow a stable local alias, or check how this receiver is used.
    fn track_mocking_receiver_read(&self, read: NodeId, pending: &mut Vec<SymbolId>) -> bool {
        #[cfg(test)]
        MOCK_USES.with(|uses| uses.set(uses.get() + 1));
        // A name in a type position is erased: it neither reads nor replaces the receiver.
        if self.type_name(read) {
            return true;
        }
        let tree = self.tree;
        let Some(parent) = tree.outer_parent(read) else {
            return false;
        };
        let member = callee_link(tree, parent).and_then(|link| match link.kind {
            CalleeLinkKind::Member(name) if tree.inner(link.input) == read => {
                Some((link.node, name))
            }
            _ => None,
        });
        if let Some((member, name)) = member {
            return self.mocking_member_use_is_tracked(member, name);
        }
        if tree.kind(parent) == "VariableDeclarator" {
            let Some(symbol) = self.local_mocking_alias(parent, read) else {
                return false;
            };
            pending.push(symbol);
            return true;
        }
        tree.kind(parent) == "UnaryExpression"
            && matches!(tree.text(parent, "operator"), Some("typeof" | "void" | "!"))
    }

    /// A receiver initializer can introduce an immutable alias whose reads stay local.
    fn local_mocking_alias(&self, declarator: NodeId, read: NodeId) -> Option<SymbolId> {
        let tree = self.tree;
        let init = tree.child(declarator, "init")?;
        if tree.inner(init) != read {
            return None;
        }
        let declaration = tree.parent(declarator)?;
        // An exported alias hands the receiver to importers, whose reads this module cannot see.
        if tree.text(declaration, "kind") != Some("const")
            || tree
                .parent(declaration)
                .is_some_and(|enclosing| tree.kind(enclosing) == "ExportNamedDeclaration")
        {
            return None;
        }
        tree.child(declarator, "id")
            .filter(|&id| tree.kind(id) == "Identifier")
            .and_then(|id| self.declares(id))
            .filter(|&symbol| !self.reassigned(symbol))
    }

    /// Accept inert helpers whose result cannot be the namespace, and the tracked loader and global
    /// stub calls with discarded results. A module mock is not accepted: a manual mock or a
    /// factory may supply another receiver.
    fn mocking_member_use_is_tracked(&self, member: NodeId, name: Option<&str>) -> bool {
        let tree = self.tree;
        let Some(call) = tree
            .outer_parent(member)
            .and_then(|parent| callee_link(tree, parent))
            .filter(|call| call.kind == CalleeLinkKind::Call && tree.inner(call.input) == member)
        else {
            return false;
        };
        let argument = tree.list(call.node, "arguments").first().copied().flatten();
        let dialect = self.setting.dialect;
        // A receiver handed to the call is a read the receiver proof refuses on its own.
        if let Some(name) = name.filter(|name| dialect.inert_mocking_members.contains(name)) {
            return !dialect.chaining_mocking_members.contains(&name)
                || self.result_is_discarded(call.node);
        }
        if !self.result_is_discarded(call.node) {
            return false;
        }
        self.tracks_discarded_mocking_call(name, argument)
    }

    /// Track discarded calls that can only load the framework or stub an unrelated key.
    fn tracks_discarded_mocking_call(&self, name: Option<&str>, argument: Option<NodeId>) -> bool {
        let tree = self.tree;
        let dialect = self.setting.dialect;
        match name {
            Some(name) if self.setting.globals && dialect.global_stub == Some(name) => argument
                .map(|key| tree.inner(key))
                .filter(|&key| tree.kind(key) == "Literal")
                .and_then(|key| tree.text(key, "value"))
                .is_some_and(|key| {
                    dialect.registration(key).is_none()
                        && dialect.namespace(key) != dialect.mocking_namespace
                }),
            Some(name) if dialect.actual_module_loader == Some(name) => {
                argument.is_some_and(|source| self.literal_framework_module(source))
            }
            _ => false,
        }
    }
}
