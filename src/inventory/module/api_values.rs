//! Proofs of reads and returned registration values.

use super::*;

impl<'s> Module<'s> {
    /// Whether `node`'s value is seen here to be a registration function or the API's namespace, or
    /// is what a call of a function returning one returns. A registration value must be read from
    /// the framework's own binding (an import, a namespace member, a global) through members the
    /// dialect knows: through a local alias, a conditional or another module's export the value is
    /// not read here, and `test.name` is a string.
    pub(super) fn holds_api(&self, node: NodeId) -> bool {
        self.holds_api_with(node, None)
    }

    /// Check callability using an existing resolution, or resolve after rejecting non-chain roots.
    pub(super) fn holds_api_with(
        &self,
        node: NodeId,
        resolved: Option<&ResolvedCallee<'s>>,
    ) -> bool {
        let Some((root, symbol)) = self.api_root(node, resolved.is_some()) else {
            return false;
        };
        // One walk: each `await` in the chain asks this again, so walking twice doubles per level.
        let owned = if resolved.is_none() {
            self.resolve(node)
        } else {
            None
        };
        let resolved = resolved.or(owned.as_ref());
        let value = resolved.map(|callee| callee.value);
        if !matches!(value, Some(Origin::Api(_) | Origin::Namespace)) {
            return self.call_of_returner(node, root, symbol);
        }
        self.owns_resolved_api(symbol, resolved)
    }

    /// A chain's eligible identifier or previously resolved namespace root.
    fn api_root(&self, node: NodeId, resolved: bool) -> Option<(NodeId, Option<SymbolId>)> {
        let tree = self.tree;
        let mut root = self.api_result(node)?;
        // A resolved join candidate can use the namespace root already proved by the resolver.
        // Other callers retain the identifier and returner boundary below.
        let namespace =
            |root| resolved && matches!(self.root_origin(root), Some((Origin::Namespace, _)));
        while let Some(link) = callee_link(tree, root) {
            if namespace(root) {
                break;
            }
            root = tree.inner(link.input);
        }
        let symbol = if tree.kind(root) == "Identifier" {
            self.read(root)
        } else if namespace(root) {
            None
        } else {
            return None;
        };
        Some((root, symbol))
    }

    /// Peel the one await admitted when checking whether a call can return the API.
    fn api_result(&self, node: NodeId) -> Option<NodeId> {
        let tree = self.tree;
        let node = tree.inner(node);
        if tree.kind(node) == "AwaitExpression" {
            return tree
                .child(node, "argument")
                .map(|argument| tree.inner(argument));
        }
        Some(node)
    }

    /// Only the call itself can hold the result of a known returner.
    fn call_of_returner(&self, node: NodeId, root: NodeId, symbol: Option<SymbolId>) -> bool {
        let tree = self.tree;
        let Some(value) = self.api_result(node) else {
            return false;
        };
        tree.kind(value) == "CallExpression"
            && tree.child(value, "callee").map(|callee| tree.inner(callee)) == Some(root)
            && symbol.is_some_and(|symbol| self.returners.contains(&symbol))
    }

    /// Require that the retained origin and every step belong to the framework API proof.
    fn owns_resolved_api(
        &self,
        symbol: Option<SymbolId>,
        resolved: Option<&ResolvedCallee<'s>>,
    ) -> bool {
        let own = symbol.is_none_or(|symbol| {
            !matches!(
                self.registration_bindings.get(&symbol),
                Some(RegistrationBinding::Alias(_))
            ) && matches!(
                self.origins.get(&symbol),
                Some(Origin::Api(_) | Origin::Namespace)
            )
        });
        let dialect = &self.setting.dialect;
        own && resolved.is_some_and(|callee| {
            callee.steps.iter().all(|step| match step {
                Step::Member(name) => {
                    dialect.registration(name).is_some()
                        || dialect.test_member(name).is_some()
                        || dialect.chain_member(name).is_some()
                }
                Step::Call => true,
            })
        })
    }

    /// The callee of a call, or the tag of a tagged template.
    pub(super) fn callee(&self, call: NodeId) -> NodeId {
        self.tree
            .child(call, "callee")
            .or_else(|| self.tree.child(call, "tag"))
            .unwrap_or(call)
    }
}
