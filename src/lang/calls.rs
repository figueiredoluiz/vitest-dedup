//! Reached local calls composed from the shared binding and statement-completion facts.

use super::operands::{OperandCompletion, OperandProof};
use super::{Declaration, NodeId, Parsed, Tree};

/// Prove that a reached call completes synchronously without observable effects.
///
/// Only zero-argument calls of immutable module-level, parameterless ordinary function
/// declarations are supported. Their bodies must have proved inert normal completion.
/// Iterator protocols remain unproved, including loops over an array literal.
/// This does not prove reachability or the surrounding module's effects. Unsupported,
/// uncertain and exhausted proofs return false, debiting the supplied shared work allowance.
pub fn call_completes_inertly(parsed: &Parsed, call: NodeId, work: &mut usize) -> bool {
    let mut proof = OperandProof::new(parsed, *work);
    let known = proof
        .local_call_body(call)
        .is_some_and(|body| proof.inert_body(body));
    *work = proof.remaining();
    known
}

impl OperandProof<'_> {
    /// Resolve the body that a reached, zero-argument call of a stable local function invokes.
    /// The caller proves reachability and what evaluating the body does.
    pub(crate) fn local_call_body(&mut self, call: NodeId) -> Option<NodeId> {
        let parsed = self.parsed();
        if parsed.parse_errors != 0 || !parsed.module_syntax_proved {
            return None;
        }
        let tree = &parsed.tree;
        let call = self.inner(call)?;
        if tree.kind(call) != "CallExpression"
            || tree.flag(call, "optional")
            || tree.list_entries(call, "arguments").next().is_some()
        {
            return None;
        }
        let callee = self.inner(tree.child(call, "callee")?)?;
        self.local_body(callee)
    }

    /// Resolve the actual binding and consume its existing immutable/read-completion result.
    fn local_body(&mut self, callee: NodeId) -> Option<NodeId> {
        let parsed = self.parsed();
        let tree = &parsed.tree;
        if tree.kind(callee) != "Identifier" {
            return None;
        }
        let symbol = parsed.scopes.symbol_at(tree.span(callee).start)?;
        let Declaration::Function(function) = parsed.scopes.symbol(symbol).declaration else {
            return None;
        };
        let body = module_body(tree, function)?;
        (self.value(callee, &mut 4096) == OperandCompletion::Proved).then_some(body)
    }

    /// Bound subtree visits and the shared evaluator's depth-limited source scans before entry.
    fn inert_body(&mut self, body: NodeId) -> bool {
        let parsed = self.parsed();
        let tree = &parsed.tree;
        let mut nodes = 0usize;
        for node in std::iter::once(body).chain(tree.descendants(body)) {
            if !self.spend(1) || tree.kind(node) == "ForOfStatement" {
                return false;
            }
            nodes += 1;
        }
        let scans = nodes.saturating_add(tree.nodes().count());
        let work = nodes.saturating_mul(scans).saturating_mul(128);
        self.spend(work) && super::completes_inertly(tree, &parsed.scopes, body)
    }
}

/// A direct module declaration is initialized independently of statement order or suite entry.
fn module_body(tree: &Tree, function: NodeId) -> Option<NodeId> {
    if tree.kind(function) != "FunctionDeclaration"
        || tree.erased_declaration(function)
        || tree.flag(function, "async")
        || tree.flag(function, "generator")
        || tree.list_entries(function, "params").next().is_some()
    {
        return None;
    }
    let parent = tree.parent(function)?;
    let enclosing = match tree.kind(parent) {
        "ExportNamedDeclaration" | "ExportDefaultDeclaration" => tree.parent(parent)?,
        _ => parent,
    };
    if tree.kind(enclosing) != "Program" {
        return None;
    }
    tree.child(function, "body")
        .filter(|&body| tree.kind(body) == "BlockStatement")
}
