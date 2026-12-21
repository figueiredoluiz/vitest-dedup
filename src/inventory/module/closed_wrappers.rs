//! Closed hook wrappers and their evaluation proof.

use super::*;

impl<'s> Module<'s> {
    /// Whether calling `function` runs nothing but hook registrations and calls of hooks-only
    /// wrappers: plain parameters, and a body of such calls (with arguments that run nothing),
    /// declarations and returns of values that run nothing, and blocks and `if`s of those on a
    /// test that runs nothing. Any other call, read, operator or default may run code that
    /// registers a test this analysis does not see.
    pub(super) fn closed(&self, function: NodeId) -> bool {
        let tree = self.tree;
        let plain = tree
            .list(function, "params")
            .into_iter()
            .all(|param| param.is_some_and(|param| tree.kind(param) == "Identifier"));
        let Some(body) = tree.child(function, "body") else {
            return false;
        };
        if !plain {
            return false;
        }
        // An async function's returned value is resolved, which may read a `then` getter.
        let returns = !tree.flag(function, "async");
        if tree.kind(body) != "BlockStatement" {
            return returns && self.hook_call(body);
        }
        self.closed_statement(body, returns)
    }

    /// Whether running `statement` runs nothing but hook registrations and calls of hooks-only
    /// wrappers (see [`Self::closed`]).
    fn closed_statement(&self, statement: NodeId, returns: bool) -> bool {
        let tree = self.tree;
        let closed = |field: &str| {
            tree.child(statement, field)
                .is_none_or(|statement| self.closed_statement(statement, returns))
        };
        match tree.kind(statement) {
            "ExpressionStatement" => tree
                .child(statement, "expression")
                .is_some_and(|call| self.hook_call(call)),
            "BlockStatement" => tree.list(statement, "body").into_iter().all(|statement| {
                statement.is_some_and(|statement| self.closed_statement(statement, returns))
            }),
            "IfStatement" => {
                tree.child(statement, "test")
                    .is_some_and(|test| self.runs_nothing(test))
                    && closed("consequent")
                    && closed("alternate")
            }
            "FunctionDeclaration"
            | "EmptyStatement"
            | "TSTypeAliasDeclaration"
            | "TSInterfaceDeclaration" => true,
            "ReturnStatement" => tree
                .child(statement, "argument")
                .is_none_or(|value| returns && self.runs_nothing(value)),
            "VariableDeclaration" => self.closed_variable_statement(statement),
            _ => false,
        }
    }

    /// A variable statement is closed when every initializer is inert or a discarded hook.
    fn closed_variable_statement(&self, statement: NodeId) -> bool {
        let tree = self.tree;
        matches!(tree.text(statement, "kind"), Some("const" | "let" | "var"))
            && tree
                .list(statement, "declarations")
                .into_iter()
                .all(|declarator| {
                    declarator.is_some_and(|declarator| {
                        let Some(id) = tree
                            .child(declarator, "id")
                            .filter(|&id| tree.kind(id) == "Identifier")
                        else {
                            return false;
                        };
                        tree.child(declarator, "init").is_none_or(|value| {
                            self.runs_nothing(value)
                                || (self.hook_call(value)
                                    && self.declares(id).is_some_and(|symbol| {
                                        self.parsed.scopes.symbol(symbol).references.is_empty()
                                    }))
                        })
                    })
                })
    }

    /// Whether `node` is a call of a hook or of a hooks-only wrapper whose arguments run nothing.
    fn hook_call(&self, node: NodeId) -> bool {
        let tree = self.tree;
        let call = tree.inner(node);
        if tree.kind(call) != "CallExpression" || !self.plain_callee(self.callee(call)) {
            return false;
        }
        match self.registration(call) {
            Some((
                SiteKind::Registers(Registers::Hook(_)) | SiteKind::Wrapper(Reach::Hook),
                ..,
            )) => self.hook_arguments(call),
            Some((SiteKind::Wrapper(Reach::Hooks), ..)) => self.arguments_run_nothing(call),
            _ => false,
        }
    }

    /// Whether a hook's arguments are functions and literals: the framework reads them (it compares
    /// a timeout), which may run a value's `valueOf`.
    pub(super) fn hook_arguments(&self, call: NodeId) -> bool {
        let tree = self.tree;
        // A hook used as a template tag is no hook call: its substitutions run first.
        tree.kind(call) == "CallExpression"
            && tree.list(call, "arguments").into_iter().all(|argument| {
                argument.is_some_and(|argument| {
                    matches!(
                        tree.kind(tree.inner(argument)),
                        "Literal" | "FunctionExpression" | "ArrowFunctionExpression"
                    )
                })
            })
    }

    /// Whether evaluating the arguments of `call`, or a tagged template's substitutions, runs no
    /// code.
    pub(super) fn arguments_run_nothing(&self, call: NodeId) -> bool {
        let tree = self.tree;
        match tree.kind(call) {
            "TaggedTemplateExpression" => tree
                .child(call, "quasi")
                .is_some_and(|quasi| tree.list(quasi, "expressions").is_empty()),
            _ => tree
                .list(call, "arguments")
                .into_iter()
                .all(|argument| argument.is_some_and(|argument| self.runs_nothing(argument))),
        }
    }

    /// Whether evaluating callee `node` runs no code and is the binding it was declared as: a
    /// lexical name never reassigned, the API as a global, or a member of an API namespace.
    fn plain_callee(&self, node: NodeId) -> bool {
        let tree = self.tree;
        let node = tree.inner(node);
        match tree.kind(node) {
            "Identifier" => self
                .read(node)
                .map_or(self.setting.globals, |symbol| !self.reassigned(symbol)),
            "MemberExpression" => {
                !tree.flag(node, "computed")
                    && tree.child(node, "object").is_some_and(|object| {
                        let object = tree.inner(object);
                        tree.kind(object) == "Identifier"
                            && self.read(object).is_some_and(|symbol| {
                                self.origins.get(&symbol) == Some(&Origin::Namespace)
                                    && !self.reassigned(symbol)
                            })
                    })
            }
            _ => false,
        }
    }

    /// Whether evaluating `node` runs no code: a literal, a lexical name, a function, a template without
    /// substitutions, or an array or object of those (no spread, no computed key).
    fn runs_nothing(&self, node: NodeId) -> bool {
        let tree = self.tree;
        let node = tree.inner(node);
        match tree.kind(node) {
            "Literal" | "FunctionExpression" | "ArrowFunctionExpression" => true,
            // A global may be an accessor; these three are fixed properties of the global object.
            "Identifier" => {
                self.read(node).is_some_and(|symbol| !self.ambient(symbol))
                    || matches!(
                        tree.text(node, "name"),
                        Some("undefined" | "NaN" | "Infinity")
                    )
            }
            "TemplateLiteral" => tree.list(node, "expressions").is_empty(),
            "ArrayExpression" => tree
                .list(node, "elements")
                .into_iter()
                .flatten()
                .all(|element| self.runs_nothing(element)),
            "ObjectExpression" => tree.list(node, "properties").into_iter().all(|property| {
                property.is_some_and(|property| {
                    tree.kind(property) == "Property"
                        && !tree.flag(property, "computed")
                        && tree
                            .child(property, "value")
                            .is_some_and(|value| self.runs_nothing(value))
                })
            }),
            _ => false,
        }
    }
}
