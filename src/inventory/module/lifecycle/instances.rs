//! Complete tracked use of a fresh intrinsic instance, with no receiver escapes.

use super::*;

impl MockEffects {
    /// A rejected use withholds the allocation rather than publishing a partial instance proof.
    pub(super) fn record_factories(&mut self, module: &Module<'_>, runtime: &Runtime) {
        for declaration in module
            .tree
            .nodes()
            .filter(|&node| module.tree.kind(node) == "VariableDeclarator")
        {
            let Some(allocation) = factory::binding(module, declaration) else {
                continue;
            };
            let symbol = allocation.symbol;
            let mut uses = Self::default();
            let owner = runtime.callback(declaration);
            let mut confined = owner.is_some();
            let tracked = module
                .parsed
                .scopes
                .symbol(symbol)
                .references
                .iter()
                .all(|reference| {
                    reference.node.is_some_and(|node| {
                        let use_owner = runtime.callback(node);
                        confined &= use_owner == owner;
                        use_owner.is_some() && uses.record_use(module, node, symbol)
                    })
                });
            if tracked {
                self.declarations.insert(allocation.statement);
                self.synchronous
                    .extend(allocation.creation.into_iter().flatten());
                self.synchronous.extend(uses.synchronous);
                self.resets.extend(uses.resets);
                if !confined {
                    self.persistent_uses.extend(uses.persistent_uses);
                }
            }
        }
    }

    /// Dispatch each read through its proved structural role.
    fn record_use(&mut self, module: &Module<'_>, read: NodeId, symbol: SymbolId) -> bool {
        let tree = module.tree;
        let Some(parent) = tree.outer_parent(read) else {
            return false;
        };
        if assertion_input(module, parent, read) {
            return self.observation(module, parent, symbol);
        }
        match tree.kind(parent) {
            "CallExpression"
                if tree.child(parent, "callee").map(|node| tree.inner(node)) == Some(read) =>
            {
                self.invocation(module, parent, symbol)
            }
            "MemberExpression"
                if tree.child(parent, "object").map(|node| tree.inner(node)) == Some(read) =>
            {
                self.member_use(module, parent, symbol)
            }
            _ => false,
        }
    }

    /// The intrinsic constant implementation receives only primitive operands.
    fn invocation(&mut self, module: &Module<'_>, call: NodeId, symbol: SymbolId) -> bool {
        if module.tree.flag(call, "optional") || !primitive_arguments(module.tree, call) {
            return false;
        }
        self.synchronous.insert(call);
        self.persistent_uses.insert(call, symbol);
        true
    }

    /// Intrinsic history matchers observe an instance without exposing it to arbitrary callbacks.
    fn observation(&mut self, module: &Module<'_>, assertion: NodeId, symbol: SymbolId) -> bool {
        let tree = module.tree;
        let Some(member) = tree.outer_parent(assertion) else {
            return false;
        };
        if !module
            .setting
            .dialect
            .mock_history_assertions
            .iter()
            .any(|&name| member_name(tree, member) == Some(name))
        {
            return false;
        }
        let Some(call) = member_call(tree, member) else {
            return false;
        };
        if !primitive_arguments(tree, call) {
            return false;
        }
        self.persistent_uses.insert(assertion, symbol);
        true
    }

    /// Instance resets and the adapter's readonly history path are the only admitted members.
    fn member_use(&mut self, module: &Module<'_>, member: NodeId, symbol: SymbolId) -> bool {
        if let Some(MockOperation::InstanceReset(reset)) = module
            .setting
            .dialect
            .mock_operation(member_name(module.tree, member))
        {
            let Some(call) = member_call(module.tree, member) else {
                return false;
            };
            if !module.tree.list(call, "arguments").is_empty() {
                return false;
            }
            self.resets.insert(call, (reset, Some(symbol)));
            self.synchronous.extend([member, call]);
            return true;
        }
        self.metadata(module, member, symbol)
    }

    /// Reading intrinsic metadata never grants a writable array or an escaping mock object.
    fn metadata(&mut self, module: &Module<'_>, member: NodeId, symbol: SymbolId) -> bool {
        let tree = module.tree;
        let mut current = member;
        let mut path = Vec::new();
        for &name in module.setting.dialect.mock_history_path {
            if member_name(tree, current) != Some(name) {
                return false;
            }
            path.push(current);
            if path.len() < module.setting.dialect.mock_history_path.len() {
                let Some(parent) = tree.outer_parent(current).filter(|&parent| {
                    tree.child(parent, "object").map(|node| tree.inner(node)) == Some(current)
                }) else {
                    return false;
                };
                current = parent;
            }
        }
        if path.is_empty()
            || !tree
                .outer_parent(current)
                .is_some_and(|call| assertion_input(module, call, current))
        {
            return false;
        }
        self.synchronous.extend(path);
        self.persistent_uses.insert(current, symbol);
        true
    }
}

/// Only a direct, non-optional call consumes an instance method.
fn member_call(tree: &Tree, member: NodeId) -> Option<NodeId> {
    let call = tree.outer_parent(member)?;
    (tree.kind(call) == "CallExpression"
        && tree.child(call, "callee").map(|node| tree.inner(node)) == Some(member)
        && !tree.flag(call, "optional"))
    .then_some(call)
}

/// Primitive operands cannot hide callbacks, spreads, getters or a throwing computation.
fn primitive_arguments(tree: &Tree, call: NodeId) -> bool {
    tree.list(call, "arguments")
        .iter()
        .all(|arg| arg.is_some_and(|arg| crate::lang::primitive(tree, tree.inner(arg))))
}

/// A direct immutable framework assertion can consume the observed value.
fn assertion_input(module: &Module<'_>, call: NodeId, argument: NodeId) -> bool {
    let tree = module.tree;
    if tree.kind(call) != "CallExpression"
        || tree.list(call, "arguments").as_slice() != [Some(argument)]
    {
        return false;
    }
    let Some(callee) = tree.child(call, "callee").map(|node| tree.inner(node)) else {
        return false;
    };
    let Some(binding) = module.read(callee) else {
        return false;
    };
    let Declaration::Import {
        import,
        specifier,
        imported: Imported::Named(name),
    } = &module.parsed.scopes.symbol(binding).declaration
    else {
        return false;
    };
    module.setting.dialect.assertion(name).is_some()
        && !module.reassigned(binding)
        && tree.text(*import, "importKind") != Some("type")
        && tree.text(*specifier, "importKind") != Some("type")
        && tree
            .child(*import, "source")
            .and_then(|source| tree.text(source, "value"))
            .is_some_and(|source| module.setting.dialect.is_api_module(source))
}
