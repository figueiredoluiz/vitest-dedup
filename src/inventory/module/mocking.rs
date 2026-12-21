//! Classification of mock calls and stable uses of their namespace.

use super::*;

impl<'s> Module<'s> {
    /// Whether this module reaches Vitest's mock APIs through a stable API binding in a way the
    /// file-wide model cannot answer: a `doMock`/`doUnmock` anywhere, a `mock`/`unmock` Vitest
    /// does not hoist outside a top-level statement, or one it hoists from anywhere but the top
    /// level or from inside another hoisted call, which makes Vitest refuse the file at load.
    ///
    /// The first two affect imports when they run, and the next core does not model that
    /// dynamic-import state; the last has no runtime context at all. The corpus refuses the file
    /// rather than comparing tests under an invented shared context.
    pub(super) fn non_hoisted_mock(&self) -> bool {
        self.tree.nodes().any(|call| match self.mock_call(call) {
            Some(MockCall::Dynamic) => !self.unreachable(call),
            Some(MockCall::InPlace) => {
                !self.unreachable(call) && self.top_level_statement(call).is_none()
            }
            // Vitest refuses the file whenever it hoists a call from anywhere but the top level,
            // reachable or not, or from inside another call it hoists.
            Some(MockCall::Hoisted) => {
                self.inside_hoisted_call(call)
                    || (self.top_level_statement(call).is_none() && !self.in_source_statement(call))
            }
            // A helper Vitest hoists (`vi.hoisted`) refuses the file the same way when nested.
            None => self.hoisted_by_spelling(call) && self.inside_hoisted_call(call),
        })
    }

    /// The reachable top-level statements calling a `mock`/`unmock` Vitest does not hoist.
    pub(super) fn in_place_mocks(&self) -> Vec<InPlaceMock> {
        let Some(namespace) = self.setting.dialect.mocking_namespace else {
            return Vec::new();
        };
        self.tree
            .nodes()
            .filter(|&call| {
                self.mock_call(call) == Some(MockCall::InPlace) && !self.unreachable(call)
            })
            .filter_map(|call| {
                let statement = self.top_level_statement(call)?;
                let (_, member) = self.member_call(call)?;
                Some(InPlaceMock {
                    statement,
                    call,
                    callee: format!("{namespace}.{member}"),
                })
            })
            .collect()
    }

    /// How a call reaching the framework's mocking namespace through a stable binding changes
    /// module state, if it is such a call.
    ///
    /// Vitest hoists by spelling, not by binding: a hoisted member is hoisted only as a plain,
    /// non-optional member of an identifier the dialect names (`vi.mock`, `vitest.unmock`).
    fn mock_call(&self, call: NodeId) -> Option<MockCall> {
        let (object, member) = self.member_call(call)?;
        let mocking = self.setting.dialect.mocking_member(member)?;
        if !self.mocking_namespace(object) {
            return None;
        }
        Some(match mocking {
            Mocking::Dynamic => MockCall::Dynamic,
            Mocking::Hoisted => {
                if self.optional_call(call) {
                    // Another hoisted call may trigger the transform for this optional call.
                    MockCall::Dynamic
                } else if self.hoisting_spelling(call, object) {
                    MockCall::Hoisted
                } else if self.imported_mock_target(call) {
                    // Only a hoisted call has its `import()` target rewritten to a path.
                    MockCall::Dynamic
                } else {
                    MockCall::InPlace
                }
            }
        })
    }

    /// The nth present argument, without copying the call's argument list.
    pub(super) fn call_argument(&self, call: NodeId, position: usize) -> Option<NodeId> {
        let Field::List(items) = self.tree.field_of(call, "arguments") else {
            return None;
        };
        items
            .iter()
            .filter_map(|item| match item {
                Field::Node(child) => Some(*child),
                _ => None,
            })
            .nth(position)
    }

    /// Whether the call's first argument is an `import()` or an awaited one.
    fn imported_mock_target(&self, call: NodeId) -> bool {
        let tree = self.tree;
        self.call_argument(call, 0)
            .map(|target| tree.inner(target))
            .map(|target| {
                if tree.kind(target) == "AwaitExpression" {
                    tree.child(target, "argument")
                        .map_or(target, |argument| tree.inner(argument))
                } else {
                    target
                }
            })
            .is_some_and(|target| tree.kind(target) == "ImportExpression")
    }

    /// Whether `call` or its callee member is optional (`vi?.mock()`, `vi.mock?.()`).
    pub(super) fn optional_call(&self, call: NodeId) -> bool {
        let tree = self.tree;
        tree.flag(call, "optional")
            || tree
                .child(call, "callee")
                .is_some_and(|callee| tree.flag(tree.inner(callee), "optional"))
    }

    /// Whether a member call is written the way the framework hoists it: a non-computed member
    /// of an identifier the dialect spells for hoisting.
    fn hoisting_spelling(&self, call: NodeId, object: NodeId) -> bool {
        let tree = self.tree;
        let object = tree.inner(object);
        tree.child(call, "callee")
            .map(|callee| tree.inner(callee))
            .is_some_and(|callee| !tree.flag(callee, "computed"))
            && tree.kind(object) == "Identifier"
            && tree
                .text(object, "name")
                .is_some_and(|name| self.setting.dialect.hoists(name))
    }

    /// Whether `node` lies inside a call the framework hoists by its spelling alone
    /// (`vi.mock`, `vitest.unmock`, `vi.hoisted`), whatever that call's binding.
    fn inside_hoisted_call(&self, node: NodeId) -> bool {
        self.tree
            .ancestors(node)
            .any(|outer| self.hoisted_by_spelling(outer))
    }

    /// Whether the framework hoists `call` by its spelling alone, whatever its binding.
    pub(super) fn hoisted_by_spelling(&self, call: NodeId) -> bool {
        self.member_call(call).is_some_and(|(object, member)| {
            self.setting.dialect.hoisted_member(member) && self.hoisting_spelling(call, object)
        })
    }

    /// The module-top-level expression statement whose expression is `call`, if there is one.
    pub(super) fn top_level_statement(&self, call: NodeId) -> Option<NodeId> {
        let tree = self.tree;
        let mut parent = tree.outer_parent(call)?;
        if tree.kind(parent) == "ChainExpression" {
            parent = tree.outer_parent(parent)?;
        }
        (tree.kind(parent) == "ExpressionStatement" && tree.parent(parent) == Some(tree.root()))
            .then_some(parent)
    }

    /// Whether `call` is the whole initializer of a runtime variable at module scope.
    pub(super) fn direct_module_initializer(&self, call: NodeId) -> bool {
        let tree = self.tree;
        let Some(declarator) = tree.outer_parent(call) else {
            return false;
        };
        if tree.kind(declarator) != "VariableDeclarator"
            || tree.child(declarator, "init").map(|init| tree.inner(init)) != Some(call)
        {
            return false;
        }
        tree.parent(declarator)
            .is_some_and(|declaration| self.module_variable_declaration(declaration))
    }

    /// Whether a runtime variable declaration is at module scope, possibly in a named export.
    pub(super) fn module_variable_declaration(&self, declaration: NodeId) -> bool {
        let tree = self.tree;
        if tree.kind(declaration) != "VariableDeclaration"
            || !matches!(
                tree.text(declaration, "kind"),
                Some("const" | "let" | "var")
            )
            || tree.erased_declaration(declaration)
        {
            return false;
        }
        tree.parent(declaration).is_some_and(|parent| {
            parent == tree.root()
                || (tree.kind(parent) == "ExportNamedDeclaration"
                    && !tree.erased_declaration(parent)
                    && tree.parent(parent) == Some(tree.root()))
        })
    }

    /// Whether `call` is a statement directly inside the block of an in-source guard,
    /// `if (import.meta.<in-source member>) { ... }`, which the framework hoists from as it does
    /// from the module's top level.
    fn in_source_statement(&self, call: NodeId) -> bool {
        let tree = self.tree;
        let Some(statement) = tree
            .outer_parent(call)
            .filter(|&parent| tree.kind(parent) == "ExpressionStatement")
        else {
            return false;
        };
        let Some(block) = tree
            .parent(statement)
            .filter(|&block| tree.kind(block) == "BlockStatement")
        else {
            return false;
        };
        let Some(guard) = tree.parent(block).filter(|&guard| {
            tree.kind(guard) == "IfStatement" && tree.child(guard, "consequent") == Some(block)
        }) else {
            return false;
        };
        let Some(member) = self.setting.dialect.in_source_member else {
            return false;
        };
        tree.child(guard, "test")
            .map(|test| tree.inner(test))
            .is_some_and(|test| {
                tree.kind(test) == "MemberExpression"
                    && !tree.flag(test, "computed")
                    && tree
                        .child(test, "property")
                        .and_then(|property| tree.text(property, "name"))
                        == Some(member)
                    && tree
                        .child(test, "object")
                        .map(|object| tree.inner(object))
                        .is_some_and(|object| self.is_import_meta(object))
            })
    }

    /// Whether this owned node reads the current module's metadata object.
    pub(super) fn is_import_meta(&self, node: NodeId) -> bool {
        let tree = self.tree;
        tree.kind(node) == "MetaProperty"
            && tree
                .child(node, "meta")
                .and_then(|meta| tree.text(meta, "name"))
                == Some("import")
            && tree
                .child(node, "property")
                .and_then(|property| tree.text(property, "name"))
                == Some("meta")
    }

    /// Whether a `vi.mock`, hoisted or in place, has a factory whose behavior is not written
    /// inline.
    pub(super) fn unreadable_mock_factory(&self) -> bool {
        self.tree.nodes().any(|call| {
            if self.tree.kind(call) != "CallExpression" {
                return false;
            }
            let Some(factory) = self.call_argument(call, 1) else {
                return false;
            };
            matches!(
                self.mock_call(call),
                Some(MockCall::Hoisted | MockCall::InPlace)
            ) && !self.inline_factory(factory)
                && !self.spy_options(factory)
        })
    }

    /// An inline factory is the only factory value the next core can preserve without evaluating
    /// a binding.
    fn inline_factory(&self, node: NodeId) -> bool {
        matches!(
            self.tree.kind(self.tree.inner(node)),
            "ArrowFunctionExpression" | "FunctionExpression"
        )
    }

    /// The one `vi.mock` option the legacy core distinguishes from both a factory and automock.
    fn spy_options(&self, node: NodeId) -> bool {
        let node = self.tree.inner(node);
        if self.tree.kind(node) != "ObjectExpression" {
            return false;
        }
        let properties: Vec<_> = self
            .tree
            .list(node, "properties")
            .into_iter()
            .flatten()
            .collect();
        matches!(properties.as_slice(), [property]
        if self.tree.kind(*property) == "Property"
            && !self.tree.flag(*property, "computed")
            && self.tree.text(*property, "kind") == Some("init")
            && property_name(self.tree, *property) == Some("spy")
            && self.tree.child(*property, "value")
                .is_some_and(|value| {
                    self.tree.text(self.tree.inner(value), "raw") == Some("true")
                }))
    }
}
