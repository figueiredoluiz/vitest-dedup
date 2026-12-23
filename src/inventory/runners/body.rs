//! Ordered reachable registration steps over the existing module inventory.

use super::{parameters, Inventory, Refusal, SiteKind, Step};
use crate::framework::Registers;
use crate::inventory::Site;
use crate::lang::{self, NodeId, Parsed};

/// Definition-time syntax whose evaluation runs no user code and reads no unknown value.
pub(crate) fn inert_declaration(parsed: &Parsed, node: NodeId) -> bool {
    let tree = &parsed.tree;
    if tree.erased_declaration(node) {
        return true;
    }
    match tree.kind(node) {
        "FunctionDeclaration"
        | "TSInterfaceDeclaration"
        | "TSTypeAliasDeclaration"
        | "TSDeclareFunction"
        | "EmptyStatement" => true,
        // A `using` declaration disposes its value when its scope ends, which runs code.
        "VariableDeclaration"
            if matches!(tree.text(node, "kind"), Some("const" | "let" | "var")) =>
        {
            tree.list(node, "declarations")
                .into_iter()
                .flatten()
                .all(|declaration| {
                    tree.child(declaration, "id")
                        .is_some_and(|id| tree.kind(id) == "Identifier")
                        && tree
                            .child(declaration, "init")
                            .is_none_or(|init| inert_value(parsed, init, &mut 4096))
                })
        }
        _ => inert_value(parsed, node, &mut 4096),
    }
}

/// Inert construction only: property reads, spreads, coercions and computed execution are unknown.
pub(super) fn inert_value(parsed: &Parsed, node: NodeId, left: &mut usize) -> bool {
    lang::operands::OperandProof::new(parsed, usize::MAX).construction(node, left)
}

/// Executable statements shared by factory and transform body readers, after TS erasure.
pub(crate) fn runtime_statements(tree: &lang::Tree, body: NodeId) -> Vec<NodeId> {
    tree.list(body, "body")
        .into_iter()
        .flatten()
        .filter(|&statement| {
            !tree.erased_declaration(statement) && tree.kind(statement) != "EmptyStatement"
        })
        .collect()
}

/// One module's template reader over what its inventory recorded.
pub(super) struct BodyReader<'a> {
    pub parsed: &'a Parsed,
    pub found: &'a Inventory,
}

/// Steps and work shared across a function and its nested suite bodies.
struct Walk {
    steps: Vec<Step>,
    remaining: usize,
}

impl BodyReader<'_> {
    /// Reads one complete template within a single work allowance.
    pub(super) fn steps(&self, function: NodeId) -> Result<Vec<Step>, Refusal> {
        let mut walk = Walk {
            steps: Vec::new(),
            remaining: 2000,
        };
        self.body(function, &mut walk)?;
        Ok(walk.steps)
    }

    /// Reads reachable operations from a block or concise body.
    fn body(&self, function: NodeId, walk: &mut Walk) -> Result<(), Refusal> {
        let tree = &self.parsed.tree;
        let root = tree.child(function, "body").ok_or(Refusal::Body)?;
        let statements: Vec<NodeId> = if tree.kind(root) == "BlockStatement" {
            tree.list(root, "body").into_iter().flatten().collect()
        } else {
            vec![root]
        };
        self.sequence(&statements, walk).map(|_| ())
    }

    /// Reads in order, stopping when a statement returns from the invocation.
    fn sequence(&self, statements: &[NodeId], walk: &mut Walk) -> Result<bool, Refusal> {
        let tree = &self.parsed.tree;
        for &statement in statements {
            if tree.erased_declaration(statement) {
                continue;
            }
            walk.remaining = walk.remaining.checked_sub(1).ok_or(Refusal::Limit)?;
            if self.statement(statement, walk)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Uses only known statement effects and already inventoried registration sites.
    fn statement(&self, statement: NodeId, walk: &mut Walk) -> Result<bool, Refusal> {
        let tree = &self.parsed.tree;
        match tree.kind(statement) {
            "ExpressionStatement" => {
                let expression = tree.child(statement, "expression").ok_or(Refusal::Body)?;
                self.expression(expression, walk)?;
            }
            "ReturnStatement" => return self.return_statement(statement, walk),
            "EmptyStatement"
            | "TSInterfaceDeclaration"
            | "TSTypeAliasDeclaration"
            | "FunctionDeclaration" => {}
            "TryStatement" => return self.try_body(statement, walk),
            "VariableDeclaration" => self.declaration(statement, walk)?,
            _ => self.expression(statement, walk)?,
        }
        Ok(false)
    }

    /// Records a returned registration, if present, and terminates the sequence.
    fn return_statement(&self, statement: NodeId, walk: &mut Walk) -> Result<bool, Refusal> {
        if let Some(argument) = self.parsed.tree.child(statement, "argument") {
            self.expression(argument, walk)?;
        }
        Ok(true)
    }

    /// An inert finally preserves the block's outcome. A catch has no modeled throw path.
    fn try_body(&self, statement: NodeId, walk: &mut Walk) -> Result<bool, Refusal> {
        let tree = &self.parsed.tree;
        let finalizer = tree.child(statement, "finalizer").ok_or(Refusal::Body)?;
        if tree.child(statement, "handler").is_some()
            || !lang::completes_inertly(tree, &self.parsed.scopes, finalizer)
        {
            return Err(Refusal::Body);
        }
        let block = tree.child(statement, "block").ok_or(Refusal::Body)?;
        let statements: Vec<_> = tree.list(block, "body").into_iter().flatten().collect();
        self.sequence(&statements, walk)
    }

    /// Matches the expression against an inventoried registration or wrapper.
    fn expression(&self, node: NodeId, walk: &mut Walk) -> Result<(), Refusal> {
        let expression = self.parsed.tree.inner(node);
        let site = self
            .found
            .sites
            .iter()
            .find(|site| site.node == expression)
            .ok_or(Refusal::Body)?;
        match site.kind {
            SiteKind::Registers(kind) => self.registration(site, kind, walk)?,
            SiteKind::Wrapper(_) => walk.steps.push(Step::Call(expression)),
        }
        Ok(())
    }

    /// A registration call, and a suite's children after it.
    fn registration(&self, site: &Site, kind: Registers, walk: &mut Walk) -> Result<(), Refusal> {
        let tree = &self.parsed.tree;
        if !site.chain.is_empty() {
            return Err(Refusal::Body);
        }
        walk.steps.push(Step::Registration(site.node, kind));
        if kind == Registers::Suite {
            let arguments = tree.list(site.node, "arguments");
            if arguments.len() != 2 {
                return Err(Refusal::Body);
            }
            let callback = tree.inner(arguments[1].ok_or(Refusal::Body)?);
            if !tree.is_function(callback) {
                return Err(Refusal::Body);
            }
            if !parameters(self.parsed, callback, self.found.direct_eval)?.is_empty() {
                return Err(Refusal::Body);
            }
            self.body(callback, walk)?;
        }
        Ok(())
    }

    /// A single const initialized by a registration runs that registration. A wrapper or
    /// unused builder can change the context, and an unproved binding can be read too early.
    fn declaration(&self, statement: NodeId, walk: &mut Walk) -> Result<(), Refusal> {
        let tree = &self.parsed.tree;
        let declarations = tree.list(statement, "declarations");
        let [Some(declarator)] = declarations.as_slice() else {
            return Err(Refusal::Body);
        };
        if tree.text(statement, "kind") != Some("const") {
            return Err(Refusal::Body);
        }
        let id = tree.child(*declarator, "id").ok_or(Refusal::Body)?;
        let init = tree.inner(tree.child(*declarator, "init").ok_or(Refusal::Body)?);
        if tree.kind(id) != "Identifier" {
            return Err(Refusal::Body);
        }
        let site = self
            .found
            .sites
            .iter()
            .find(|site| site.node == init)
            .ok_or(Refusal::Body)?;
        match site.kind {
            SiteKind::Registers(kind) => self.registration(site, kind, walk),
            SiteKind::Wrapper(_) => Err(Refusal::Body),
        }
    }
}
