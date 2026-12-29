//! Fresh constant-return intrinsic allocations with immutable lexical identity.

use super::*;

/// A proved allocation carries only the nodes whose creation cannot defer user work.
pub(super) struct Allocation {
    pub symbol: SymbolId,
    pub statement: NodeId,
    pub creation: [Option<NodeId>; 3],
}

/// Namespace identity and implementation completion are independent obligations.
pub(super) fn binding(module: &Module<'_>, declaration: NodeId) -> Option<Allocation> {
    let tree = module.tree;
    let (symbol, statement) = immutable_binding(module, declaration)?;
    let init = tree.inner(tree.child(declaration, "init")?);
    if tree.kind(init) != "CallExpression" || tree.flag(init, "optional") {
        return None;
    }
    let callee = tree.inner(tree.child(init, "callee")?);
    let operation = module
        .setting
        .dialect
        .mock_operation(member_name(tree, callee));
    if operation != Some(MockOperation::Factory)
        || !module.mocking_namespace(tree.child(callee, "object")?)
    {
        return None;
    }
    implementation(tree, init)?;
    let callback = tree
        .list(init, "arguments")
        .first()
        .copied()
        .flatten()
        .map(|node| tree.inner(node));
    Some(Allocation {
        symbol,
        statement,
        creation: [Some(init), Some(callee), callback],
    })
}

/// Zero arguments and one constant-return callback are the complete allocation grammar.
fn implementation(tree: &Tree, init: NodeId) -> Option<()> {
    match tree.list(init, "arguments").as_slice() {
        [] => {}
        [Some(callback)] => constant_implementation(tree, tree.inner(*callback))?,
        _ => return None,
    }
    Some(())
}

/// One runtime const binding preserves allocation identity and cannot replace the instance.
fn immutable_binding(module: &Module<'_>, declaration: NodeId) -> Option<(SymbolId, NodeId)> {
    let tree = module.tree;
    let statement = tree.parent(declaration)?;
    if tree.text(statement, "kind") != Some("const")
        || tree.flag(statement, "declare")
        || tree.list(statement, "declarations").len() != 1
    {
        return None;
    }
    let id = tree.child(declaration, "id")?;
    (tree.kind(id) == "Identifier").then_some(())?;
    let symbol = module.declares(id)?;
    (!module.reassigned(symbol)).then_some((symbol, statement))
}

/// Invocation cannot schedule work, throw, read a getter or execute arbitrary user code.
fn constant_implementation(tree: &Tree, callback: NodeId) -> Option<()> {
    tree.is_function(callback).then_some(())?;
    let mut body = tree.inner(tree.synchronous_body_without_parameters(callback)?);
    if tree.kind(body) == "BlockStatement" {
        let statements = tree.list(body, "body");
        let [Some(statement)] = statements.as_slice() else {
            return None;
        };
        (tree.kind(*statement) == "ReturnStatement").then_some(())?;
        body = tree.inner(tree.child(*statement, "argument")?);
    }
    crate::lang::primitive(tree, body).then_some(())
}
