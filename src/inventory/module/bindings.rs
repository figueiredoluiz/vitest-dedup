//! Shared binding and global identity facts.

use super::*;

impl<'s> Module<'s> {
    /// The symbol an identifier node reads.
    pub(super) fn read(&self, node: NodeId) -> Option<SymbolId> {
        match self.parsed.scopes.name_at(self.tree.span(node).start)? {
            Name::Reference(symbol) => symbol,
            Name::Binding(_) => None,
        }
    }

    /// The symbol a binding identifier node declares.
    pub(super) fn declares(&self, node: NodeId) -> Option<SymbolId> {
        match self.parsed.scopes.name_at(self.tree.span(node).start)? {
            Name::Binding(symbol) => symbol,
            Name::Reference(_) => None,
        }
    }

    /// Whether `symbol` may hold anything but what it was declared with: it is declared more than
    /// once, something writes it, or a direct `eval` may. Every reading of a name's value asks this.
    pub(super) fn reassigned(&self, symbol: SymbolId) -> bool {
        self.evaluates
            || self.redeclared.contains(&symbol)
            || crate::lang::proof::unwritten(&self.parsed.scopes, symbol).is_none()
    }

    /// The bindings more than one declaration binds: patterns, parameters and catch bindings
    /// included. A type sharing a name binds no value, so it is not one.
    pub(super) fn redeclarations(&self) -> HashSet<SymbolId> {
        let tree = self.tree;
        let mut seen = HashSet::new();
        tree.nodes()
            .flat_map(|node| {
                let (binding, params) = match tree.kind(node) {
                    "VariableDeclarator" => (tree.child(node, "id"), false),
                    "FunctionDeclaration" => (tree.child(node, "id"), true),
                    "CatchClause" => (tree.child(node, "param"), false),
                    "FunctionExpression" | "ArrowFunctionExpression" => (None, true),
                    _ => (None, false),
                };
                let params = if params {
                    tree.list(node, "params")
                } else {
                    Vec::new()
                };
                binding.into_iter().chain(params.into_iter().flatten())
            })
            .flat_map(|binding| bound_symbols(tree, &self.parsed.scopes, binding))
            .filter(|&symbol| !seen.insert(symbol))
            .collect()
    }

    /// The names the module writes through the global object, in an assignment, a pattern, a
    /// `for` head or an update, `None` for a key only known when it runs.
    pub(super) fn global_writes(&self) -> HashSet<Option<String>> {
        let tree = self.tree;
        tree.nodes()
            .filter_map(|node| match tree.kind(node) {
                "AssignmentExpression" | "ForOfStatement" | "ForInStatement" => {
                    tree.child(node, "left")
                }
                "UpdateExpression" => tree.child(node, "argument"),
                _ => None,
            })
            .flat_map(|target| std::iter::once(target).chain(tree.descendants(target)))
            .filter(|&target| self.global_member(target))
            .map(|member| {
                let member = tree.inner(member);
                let property = tree.child(member, "property")?;
                let key = if !tree.flag(member, "computed") {
                    tree.text(property, "name")
                } else if tree.kind(property) == "Literal" {
                    tree.text(property, "value")
                } else {
                    None
                };
                key.map(str::to_owned)
            })
            .collect()
    }

    /// Whether `node` is a member of the global object.
    pub(super) fn global_member(&self, node: NodeId) -> bool {
        let tree = self.tree;
        let node = tree.inner(node);
        tree.kind(node) == "MemberExpression"
            && tree
                .child(node, "object")
                .is_some_and(|object| self.global_object(tree.inner(object)))
    }

    /// A global-object spelling without a local binding.
    pub(super) fn global_object(&self, node: NodeId) -> bool {
        self.tree.kind(node) == "Identifier"
            && self
                .tree
                .text(node, "name")
                .is_some_and(|name| GLOBAL_OBJECTS.contains(&name))
            && self.read(node).is_none()
    }

    /// Whether `symbol` is only declared to the type checker: `declare` gives it no value.
    pub(super) fn ambient(&self, symbol: SymbolId) -> bool {
        let tree = self.tree;
        match self.parsed.scopes.symbol(symbol).declaration {
            Declaration::Variable(declarator) => tree
                .outer_parent(declarator)
                .is_some_and(|declaration| tree.flag(declaration, "declare")),
            Declaration::Function(function) => tree.kind(function) == "TSDeclareFunction",
            Declaration::Class(class) => tree.flag(class, "declare"),
            _ => false,
        }
    }

    /// Every variable declarator with an initializer: the declarator, its pattern and its init.
    pub(super) fn initialized_declarators(&self) -> Vec<InitializedDeclarator> {
        let tree = self.tree;
        tree.nodes()
            .filter(|&node| tree.kind(node) == "VariableDeclarator")
            .filter_map(|node| Some((node, tree.child(node, "id")?, tree.child(node, "init")?)))
            .collect()
    }
}
