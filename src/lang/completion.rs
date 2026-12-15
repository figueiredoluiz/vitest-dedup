//! Statement completions: whether a statement runs no code and ends where it started, so it sets
//! nothing up for the code around it.

use super::{proof, Declaration, Field, NodeId, Scopes, Tree};
use serde_json::Value;
use std::collections::BTreeSet;

/// Nesting the evaluator follows before it gives up; deeper statements are not inert.
const MAX_DEPTH: u32 = 64;

/// How evaluating a statement can end.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Completion {
    /// It falls through to the next statement.
    Normal,
    /// A bare `return` leaves the enclosing function.
    Return,
    /// `break`, with its label when it has one.
    Break(Option<String>),
    /// `continue`, with its label when it has one.
    Continue(Option<String>),
}

/// Every way a statement can end, or `None` when it may run code or the evaluator cannot tell.
type Completions = Option<BTreeSet<Completion>>;

/// One completion.
fn only(completion: Completion) -> Completions {
    Some(BTreeSet::from([completion]))
}

/// Whether `statement` declares nothing, evaluates only primitive values, and ends normally on
/// every path: each `return`, `break` and `continue` it reaches is consumed inside it, after any
/// `finally` that overrides it, and each loop ends.
pub fn completes_inertly(tree: &Tree, scopes: &Scopes, statement: NodeId) -> bool {
    Evaluator { tree, scopes }.completes_inertly(statement)
}

/// Whether a loop binding declares one fresh block-scoped name without entry-time evaluation.
pub(crate) fn fresh_loop_binding(tree: &Tree, left: NodeId) -> bool {
    tree.kind(left) == "VariableDeclaration"
        && matches!(tree.text(left, "kind"), Some("const" | "let"))
        && matches!(tree.list(left, "declarations").as_slice(), [Some(declarator)]
            if tree.child(*declarator, "init").is_none()
                && tree.child(*declarator, "id").is_some_and(|id| tree.kind(id) == "Identifier"))
}

/// The strongest evidence of an evaluated expression in a proved module.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ModuleExpressions {
    None,
    Unconditional,
    SelectedBranch,
}

/// Prove a module completes with only inert statements, safe top-level declarations, and admitted
/// module links and expressions. Identify whether any admitted expression runs, including cases
/// where one runs inside a statically selected if arm.
pub(crate) fn selected_module_expression(
    tree: &Tree,
    scopes: &Scopes,
    permits_link: impl Fn(NodeId) -> bool,
    permits_expression: impl Fn(NodeId) -> bool,
) -> Option<ModuleExpressions> {
    // Reject hoisted bindings in branches and reserved double-underscore module bindings.
    if scopes.symbols().any(|id| {
        let symbol = scopes.symbol(id);
        symbol.top_level
            && !matches!(symbol.declaration, Declaration::Import { .. })
            && scopes.declaration_node(id).is_none_or(|declaration| {
                !std::iter::once(declaration)
                    .chain(tree.ancestors(declaration))
                    .any(|node| tree.erased_declaration(node))
                    && !safe_top_level_symbol(tree, declaration, &symbol.name)
            })
    }) {
        return None;
    }
    Evaluator { tree, scopes }.selected_expression(
        tree.root(),
        false,
        &permits_link,
        &permits_expression,
        0,
    )
}

/// Whether `name` can collide with a transform-generated module-wrapper binding, or with the
/// `then` a module runner invokes on a namespace object when it resolves an import (Vitest
/// 5.1.2 aborts or hangs collection before the helper registers, even for a side-effect import).
fn reserved_binding(name: &str) -> bool {
    name.starts_with("__") || name == "then"
}

/// The exported names an export clause spells.
fn exported_names<'a>(tree: &'a Tree, statement: NodeId) -> impl Iterator<Item = String> + 'a {
    tree.list(statement, "specifiers")
        .into_iter()
        .flatten()
        .map(move |specifier| {
            tree.child(specifier, "exported")
                .map(|exported| crate::lang::syntax::export_name(tree, exported))
                .unwrap_or_default()
        })
}

/// Whether a top-level symbol comes from a direct, inert Program declaration.
fn safe_top_level_symbol(tree: &Tree, declaration: NodeId, name: &str) -> bool {
    if reserved_binding(name) {
        return false;
    }
    let root = tree.root();
    let direct = |node: NodeId| {
        tree.parent(node) == Some(root)
            || tree.parent(node).is_some_and(|parent| {
                matches!(
                    tree.kind(parent),
                    "ExportNamedDeclaration" | "ExportDefaultDeclaration"
                ) && tree.parent(parent) == Some(root)
            })
    };
    match tree.kind(declaration) {
        "FunctionDeclaration" => direct(declaration),
        "VariableDeclarator" => tree
            .parent(declaration)
            .is_some_and(|decl| direct(decl) && safe_primitive_const(tree, decl)),
        _ => false,
    }
}

/// Whether `decl` is a `const` declaration binding non-reserved identifiers to primitive literals.
fn safe_primitive_const(tree: &Tree, decl: NodeId) -> bool {
    tree.kind(decl) == "VariableDeclaration"
        && tree.text(decl, "kind") == Some("const")
        && tree.list(decl, "declarations").into_iter().all(|item| {
            item.is_some_and(|declarator| {
                tree.child(declarator, "id").is_some_and(|id| {
                    tree.kind(id) == "Identifier"
                        && tree
                            .text(id, "name")
                            .is_some_and(|name| !reserved_binding(name))
                }) && tree
                    .child(declarator, "init")
                    .is_some_and(|init| primitive(tree, tree.inner(init)))
            })
        })
}

/// Whether `statement` is a direct Program-level inert declaration or local export.
fn safe_top_level_declaration(tree: &Tree, statement: NodeId) -> bool {
    let safe_decl = |decl: NodeId| match tree.kind(decl) {
        "VariableDeclaration" => safe_primitive_const(tree, decl),
        "FunctionDeclaration" => tree
            .child(decl, "id")
            .and_then(|id| tree.text(id, "name"))
            .is_none_or(|name| !reserved_binding(name)),
        _ => false,
    };
    match tree.kind(statement) {
        "VariableDeclaration" | "FunctionDeclaration" => safe_decl(statement),
        "ExportNamedDeclaration" if tree.child(statement, "source").is_none() => {
            tree.child(statement, "declaration").is_none_or(safe_decl)
                && exported_names(tree, statement).all(|name| !reserved_binding(&name))
        }
        "ExportDefaultDeclaration" => tree
            .child(statement, "declaration")
            .is_some_and(|decl| safe_decl(decl) || primitive(tree, tree.inner(decl))),
        _ => false,
    }
}

/// Reads completions over one module's tree and bindings.
struct Evaluator<'a> {
    tree: &'a Tree,
    scopes: &'a Scopes,
}

impl Evaluator<'_> {
    /// Track only expressions reached by ordinary blocks and branches with a fixed Boolean.
    fn selected_expression(
        &self,
        statement: NodeId,
        in_arm: bool,
        permits_link: &impl Fn(NodeId) -> bool,
        permits_expression: &impl Fn(NodeId) -> bool,
        depth: u32,
    ) -> Option<ModuleExpressions> {
        if depth > MAX_DEPTH {
            return None;
        }
        let tree = self.tree;
        let visit = |child, in_arm| {
            self.selected_expression(child, in_arm, permits_link, permits_expression, depth + 1)
        };
        match tree.kind(statement) {
            "Program" | "BlockStatement" => {
                let mut selected = ModuleExpressions::None;
                for child in tree.list(statement, "body") {
                    selected = selected.max(visit(child?, in_arm)?);
                }
                Some(selected)
            }
            "IfStatement" => {
                let test = tree.inner(tree.child(statement, "test")?);
                let arm = match (tree.kind(test), tree.field_of(test, "value")) {
                    ("Literal", Field::Value(Value::Bool(true))) => "consequent",
                    ("Literal", Field::Value(Value::Bool(false))) => "alternate",
                    _ => return None,
                };
                tree.child(statement, arm)
                    .map_or(Some(ModuleExpressions::None), |child| visit(child, true))
            }
            "ImportDeclaration" | "ExportAllDeclaration" if permits_link(statement) => {
                Some(ModuleExpressions::None)
            }
            "ExportNamedDeclaration"
                if tree.child(statement, "source").is_some() && permits_link(statement) =>
            {
                // A re-export clause spells this module's own surface, so a reserved exported
                // name (a callable `then`, a transform wrapper) cannot be proved inert.
                exported_names(tree, statement)
                    .all(|name| !reserved_binding(&name))
                    .then_some(ModuleExpressions::None)
            }
            "ExpressionStatement"
                if permits_expression(tree.inner(tree.child(statement, "expression")?)) =>
            {
                Some(if in_arm {
                    ModuleExpressions::SelectedBranch
                } else {
                    ModuleExpressions::Unconditional
                })
            }
            _ => (tree.erased_declaration(statement)
                || tree.empty_export(statement)
                || (depth == 1 && safe_top_level_declaration(tree, statement))
                || self.completes_inertly(statement))
            .then_some(ModuleExpressions::None),
        }
    }

    /// Whether `statement` declares nothing, evaluates only primitive values, and ends normally on
    /// every path: each `return`, `break` and `continue` it reaches is consumed inside it, after
    /// any `finally` that overrides it. Its loops end: a `for...of` over an array literal, or a loop
    /// whose every iteration leaves it.
    fn completes_inertly(&self, statement: NodeId) -> bool {
        !self.declares(statement)
            && self
                .completions(statement, &[], 0)
                .is_some_and(|completions| completions == BTreeSet::from([Completion::Normal]))
    }

    /// Whether `statement` holds a declaration anywhere, reachable or not: hoisting binds a `var`
    /// or a function in the enclosing scope whether or not it runs. A `for...of` binding is the
    /// loop's own, checked where the loop is read.
    fn declares(&self, statement: NodeId) -> bool {
        let tree = self.tree;
        std::iter::once(statement)
            .chain(tree.descendants(statement))
            .any(|node| {
                tree.kind(node).ends_with("Declaration")
                    && !tree.parent(node).is_some_and(|parent| {
                        tree.kind(parent) == "ForOfStatement"
                            && tree.child(parent, "left") == Some(node)
                    })
            })
    }

    /// The completions of `statement`; `labels` are the labels directly on it.
    fn completions(&self, statement: NodeId, labels: &[String], depth: u32) -> Completions {
        let tree = self.tree;
        if depth > MAX_DEPTH {
            return None;
        }
        let depth = depth + 1;
        match tree.kind(statement) {
            "EmptyStatement" => only(Completion::Normal),
            "ExpressionStatement" => self
                .primitive_read(tree.child(statement, "expression")?)
                .then_some(BTreeSet::from([Completion::Normal])),
            "BlockStatement" => self.sequence(&tree.list(statement, "body"), depth),
            "BreakStatement" => only(Completion::Break(self.label(statement))),
            "ContinueStatement" => only(Completion::Continue(self.label(statement))),
            "ReturnStatement" if tree.child(statement, "argument").is_none() => {
                only(Completion::Return)
            }
            "LabeledStatement" => {
                let mut labels = labels.to_vec();
                labels.push(self.label(statement)?);
                let body = tree.child(statement, "body")?;
                let inner = self.completions(body, &labels, depth)?;
                let own = labels.last().cloned();
                Some(
                    inner
                        .into_iter()
                        .map(|completion| match completion {
                            Completion::Break(label) if label.is_some() && label == own => {
                                Completion::Normal
                            }
                            completion => completion,
                        })
                        .collect(),
                )
            }
            "IfStatement" => {
                if !self.primitive_read(tree.child(statement, "test")?) {
                    return None;
                }
                let mut out = self.completions(tree.child(statement, "consequent")?, &[], depth)?;
                match tree.child(statement, "alternate") {
                    Some(alternate) => out.extend(self.completions(alternate, &[], depth)?),
                    None => {
                        out.insert(Completion::Normal);
                    }
                }
                Some(out)
            }
            "SwitchStatement" => self.switch(statement, depth),
            "TryStatement" => {
                // A handler would run only if the block threw, and the block evaluates nothing
                // that throws; it is refused rather than reasoned about.
                if tree.child(statement, "handler").is_some() {
                    return None;
                }
                let block = self.completions(tree.child(statement, "block")?, &[], depth)?;
                let Some(finalizer) = tree.child(statement, "finalizer") else {
                    return Some(block);
                };
                let mut finally = self.completions(finalizer, &[], depth)?;
                // A finalizer that ends normally lets the block's completion stand; one that ends
                // abruptly replaces it.
                if finally.remove(&Completion::Normal) {
                    finally.extend(block);
                }
                Some(finally)
            }
            "WhileStatement" => {
                if !self.primitive_read(tree.child(statement, "test")?) {
                    return None;
                }
                self.r#loop(tree.child(statement, "body")?, labels, false, depth)
            }
            // `for (;;)` and `for (; x;)` iterate like `while`: they end only if no iteration
            // reaches the next, or the condition is read as primitive and the body leaves.
            "ForStatement" => {
                if tree.child(statement, "init").is_some()
                    || tree.child(statement, "update").is_some()
                {
                    return None;
                }
                if let Some(test) = tree.child(statement, "test") {
                    if !self.primitive_read(test) {
                        return None;
                    }
                }
                self.r#loop(tree.child(statement, "body")?, labels, false, depth)
            }
            "ForOfStatement" => {
                if tree.flag(statement, "await")
                    || !fresh_loop_binding(tree, tree.child(statement, "left")?)
                {
                    return None;
                }
                let right = tree.inner(tree.child(statement, "right")?);
                let finite = tree.kind(right) == "ArrayExpression"
                    && tree
                        .list(right, "elements")
                        .into_iter()
                        .flatten()
                        .all(|element| self.primitive_read(element));
                if !finite {
                    return None;
                }
                self.r#loop(tree.child(statement, "body")?, labels, true, depth)
            }
            _ => None,
        }
    }

    /// The completions of a statement list run in order. A statement after one that cannot end
    /// normally never runs.
    fn sequence(&self, statements: &[Option<NodeId>], depth: u32) -> Completions {
        let mut out = BTreeSet::new();
        let mut reachable = true;
        for statement in statements {
            let statement = (*statement)?;
            if !reachable {
                continue;
            }
            let mut completions = self.completions(statement, &[], depth)?;
            reachable = completions.remove(&Completion::Normal);
            out.extend(completions);
        }
        if reachable {
            out.insert(Completion::Normal);
        }
        Some(out)
    }

    /// A `switch` over primitives: control enters at any case, or at none when there is no
    /// `default`, and falls through the cases after it. An unlabeled `break` ends the switch.
    fn switch(&self, statement: NodeId, depth: u32) -> Completions {
        let tree = self.tree;
        if !self.primitive_read(tree.child(statement, "discriminant")?) {
            return None;
        }
        let cases: Vec<NodeId> = tree
            .list(statement, "cases")
            .into_iter()
            .collect::<Option<_>>()?;
        let mut defaulted = false;
        for &case in &cases {
            match tree.child(case, "test") {
                Some(test) if !self.primitive_read(test) => return None,
                Some(_) => {}
                None => defaulted = true,
            }
        }
        let mut out = BTreeSet::new();
        if !defaulted {
            out.insert(Completion::Normal);
        }
        // Entering at a case runs it and, when it ends normally, falls into the next: each case
        // is read once, from the last back, so nested switches cost their size.
        let mut after = BTreeSet::from([Completion::Normal]);
        for &case in cases.iter().rev() {
            let mut entered = self.sequence(&tree.list(case, "consequent"), depth)?;
            if entered.remove(&Completion::Normal) {
                entered.extend(after.iter().cloned());
            }
            out.extend(entered.iter().cloned());
            after = entered;
        }
        Some(
            out.into_iter()
                .map(|completion| match completion {
                    Completion::Break(None) => Completion::Normal,
                    completion => completion,
                })
                .collect(),
        )
    }

    /// A loop body's completions, as the loop's own. An unlabeled `break` or one naming the loop
    /// leaves it; normal completion and a `continue` it consumes start the next iteration, so the
    /// loop ends only if it is `finite` or no iteration can reach the next.
    fn r#loop(&self, body: NodeId, labels: &[String], finite: bool, depth: u32) -> Completions {
        let ours =
            |label: &Option<String>| label.as_ref().is_none_or(|label| labels.contains(label));
        let mut out = BTreeSet::from([Completion::Normal]);
        let mut repeats = false;
        for completion in self.completions(body, &[], depth)? {
            match completion {
                Completion::Break(label) if ours(&label) => {}
                Completion::Continue(label) if ours(&label) => repeats = true,
                Completion::Normal => repeats = true,
                completion => {
                    out.insert(completion);
                }
            }
        }
        (finite || !repeats).then_some(out)
    }

    /// Whether evaluating `node` reads only a primitive: a literal, or a `const` initialized to one
    /// that has run before `node` does, so the read neither calls code nor meets its temporal dead
    /// zone.
    fn primitive_read(&self, node: NodeId) -> bool {
        let tree = self.tree;
        let node = tree.inner(node);
        match tree.kind(node) {
            "Literal" => primitive(tree, node),
            "Identifier" => {
                let Some(symbol) = self.scopes.symbol_at(tree.span(node).start) else {
                    return false;
                };
                let Declaration::Variable(declarator) = self.scopes.symbol(symbol).declaration
                else {
                    return false;
                };
                // `declare const` is erased: the read reaches a global, which may be a getter.
                tree.parent(declarator).is_some_and(|declaration| {
                    tree.text(declaration, "kind") == Some("const")
                        && !tree.erased_declaration(declaration)
                        && self.initialized_before(declarator, node)
                }) && tree
                    .child(declarator, "id")
                    .is_some_and(|id| tree.kind(id) == "Identifier")
                    && tree
                        .child(declarator, "init")
                        .is_some_and(|init| primitive(tree, tree.inner(init)))
            }
            _ => false,
        }
    }

    /// Whether `declarator` has run whenever `read` does ([`proof::initialized`]), with `read` in a
    /// later statement of the list and in no function declaration at all: stricter than the
    /// proof, which admits a read in a function that also holds the declaration.
    fn initialized_before(&self, declarator: NodeId, read: NodeId) -> bool {
        let tree = self.tree;
        let Some(declaration) = tree.parent(declarator) else {
            return false;
        };
        let Some(body) = tree.parent(declaration) else {
            return false;
        };
        proof::initialized(tree, declarator, read).is_some()
            && !tree
                .ancestors(read)
                .any(|ancestor| tree.kind(ancestor) == "FunctionDeclaration")
            && tree.ancestors(read).any(|statement| {
                tree.parent(statement) == Some(body)
                    && tree.span(statement).start >= tree.span(declaration).end
            })
    }

    /// The label a labeled statement, `break` or `continue` names.
    fn label(&self, statement: NodeId) -> Option<String> {
        let tree = self.tree;
        tree.child(statement, "label")
            .and_then(|label| tree.text(label, "name"))
            .map(str::to_owned)
    }
}

/// Primitive values only; regular expressions allocate.
pub(crate) fn primitive(tree: &Tree, node: NodeId) -> bool {
    tree.kind(node) == "Literal" && !matches!(tree.field_of(node, "regex"), Field::Object(_))
}
