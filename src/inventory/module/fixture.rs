//! Fixture extension proofs, including stored builders and their selected loads.

use super::*;

impl<'s> Module<'s> {
    /// Whether a `test.extend` call supplies a fixture value the next core cannot model.
    pub(super) fn unreadable_fixture(&self) -> bool {
        self.tree
            .nodes()
            .any(|call| self.unreadable_fixture_call(call))
    }

    /// The directly exported builders whose fixture values are unreadable.
    pub(super) fn unreadable_fixture_exports(&self) -> HashSet<SymbolId> {
        self.tree
            .nodes()
            .filter(|&call| self.unreadable_fixture_call(call))
            .filter_map(|call| {
                let declarator = self.tree.parent(call)?;
                (self.tree.kind(declarator) == "VariableDeclarator")
                    .then(|| self.tree.child(declarator, "id"))
                    .flatten()
                    .filter(|&id| self.tree.kind(id) == "Identifier")
                    .and_then(|id| self.declares(id))
            })
            .collect()
    }

    /// Whether one reachable `test.extend` call supplies a fixture value the next core cannot
    /// model.
    fn unreadable_fixture_call(&self, call: NodeId) -> bool {
        let Some((object, member)) = self.member_call(call) else {
            return false;
        };
        if self.setting.dialect.chain_member(member) != Some(Chain::FixtureExtension)
            || !matches!(
                self.value_origin(object),
                Some(Origin::Api(Registers::Test) | Origin::Derived(Registers::Test))
            )
        {
            return false;
        }
        if self.unreachable(call) {
            return false;
        }
        let arguments: Vec<NodeId> = self
            .tree
            .list(call, "arguments")
            .into_iter()
            .flatten()
            .collect();
        if self.readable_fixture_builder(&arguments) {
            return false;
        }
        let Some(fixtures) = arguments.first().copied() else {
            return true;
        };
        let fixtures = self.tree.inner(fixtures);
        if self.tree.kind(fixtures) != "ObjectExpression" {
            return true;
        }
        self.tree
            .list(fixtures, "properties")
            .into_iter()
            .flatten()
            .any(|property| {
                self.tree.kind(property) != "Property"
                    || self.tree.flag(property, "computed")
                    || self
                        .tree
                        .child(property, "value")
                        .is_none_or(|value| !self.fixture_value(value))
            })
    }

    /// The object and static member name of a call through a member expression.
    pub(super) fn member_call(&self, call: NodeId) -> Option<(NodeId, &str)> {
        (self.tree.kind(call) == "CallExpression")
            .then(|| self.tree.child(call, "callee"))
            .flatten()
            .map(|callee| self.tree.inner(callee))
            .filter(|&callee| self.tree.kind(callee) == "MemberExpression")
            .and_then(|callee| {
                Some((
                    self.tree.child(callee, "object")?,
                    member_name(self.tree, callee)?,
                ))
            })
    }

    /// Whether builder arguments need no evaluation beyond the value forms this core retains.
    fn readable_fixture_builder(&self, arguments: &[NodeId]) -> bool {
        match arguments {
            [name, value] => {
                self.tree.kind(self.tree.inner(*name)) == "Literal" && self.fixture_value(*value)
            }
            [name, options, value] => {
                self.tree.kind(self.tree.inner(*name)) == "Literal"
                    && self.tree.kind(self.tree.inner(*options)) == "ObjectExpression"
                    && self.fixture_value(*options)
                    && self.fixture_value(*value)
            }
            _ => false,
        }
    }

    /// The public names that export a local builder with an unreadable fixture.
    pub(super) fn fixture_export_names(&self, symbols: &HashSet<SymbolId>) -> HashSet<String> {
        let tree = self.tree;
        let mut names = HashSet::new();
        let statements = tree.list(tree.root(), "body");
        for statement in statements.into_iter().flatten() {
            match tree.kind(statement) {
                "ExportNamedDeclaration" if tree.child(statement, "source").is_none() => {
                    self.collect_declared_fixture_export_names(statement, symbols, &mut names);
                    for (local, exported) in specifiers(tree, statement) {
                        if self
                            .read(local)
                            .is_some_and(|symbol| symbols.contains(&symbol))
                        {
                            names.insert(export_name(tree, exported));
                        }
                    }
                }
                "ExportDefaultDeclaration" => {
                    if let Some(declaration) = tree.child(statement, "declaration") {
                        let declaration = tree.inner(declaration);
                        if self
                            .read(declaration)
                            .is_some_and(|symbol| symbols.contains(&symbol))
                        {
                            names.insert("default".to_owned());
                        }
                    }
                }
                _ => {}
            }
        }
        names
    }

    /// The public variable names declared by this fixture export.
    fn collect_declared_fixture_export_names(
        &self,
        statement: NodeId,
        symbols: &HashSet<SymbolId>,
        names: &mut HashSet<String>,
    ) {
        let tree = self.tree;
        names.extend(
            tree.child(statement, "declaration")
                .into_iter()
                .flat_map(|declaration| tree.list(declaration, "declarations"))
                .flatten()
                .filter_map(|declarator| tree.child(declarator, "id"))
                .filter(|&id| {
                    self.declares(id)
                        .is_some_and(|symbol| symbols.contains(&symbol))
                })
                .filter_map(|id| tree.text(id, "name").map(str::to_owned)),
        );
    }

    /// Fixture literals, setup functions and recursively literal containers are stable values;
    /// every other expression requires evaluation or a normal-form representation this core does
    /// not yet retain.
    fn fixture_value(&self, node: NodeId) -> bool {
        let node = self.tree.inner(node);
        match self.tree.kind(node) {
            "ArrowFunctionExpression" | "FunctionExpression" | "Literal" => true,
            "UnaryExpression" => {
                matches!(self.tree.text(node, "operator"), Some("+") | Some("-"))
                    && self.tree.child(node, "argument").is_some_and(|argument| {
                        self.tree.kind(self.tree.inner(argument)) == "Literal"
                    })
            }
            "TemplateLiteral" => self.tree.list(node, "expressions").is_empty(),
            "ArrayExpression" => self
                .tree
                .list(node, "elements")
                .into_iter()
                .flatten()
                .all(|element| self.fixture_value(element)),
            "ObjectExpression" => self
                .tree
                .list(node, "properties")
                .into_iter()
                .flatten()
                .all(|property| {
                    self.tree.kind(property) == "Property"
                        && !self.tree.flag(property, "computed")
                        && self
                            .tree
                            .child(property, "value")
                            .is_some_and(|value| self.fixture_value(value))
                }),
            _ => false,
        }
    }
}
