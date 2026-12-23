//! The caller's owned bindings and member paths for a returned factory result.

use crate::lang::{self, NodeId, Parsed, SymbolId, Tree};

/// One call through a statically selected returned-object path.
pub(super) struct ReturnedMemberCall {
    pub call: NodeId,
    pub path: Vec<String>,
}

/// One const factory result and every member invocation using it.
pub(super) struct ReturnedBinding {
    pub factory_call: NodeId,
    pub calls: Vec<ReturnedMemberCall>,
}

/// A const factory result can be consumed only through static member calls.
pub(super) fn returned_result_binding(
    parsed: &Parsed,
    statement: NodeId,
    direct_eval: bool,
) -> Option<ReturnedBinding> {
    if direct_eval {
        return None;
    }
    let tree = &parsed.tree;
    let (pattern, init) = factory_initializer(tree, statement)?;
    let bindings = selected_bindings(parsed, pattern)?;
    if bindings.is_empty()
        || bindings
            .iter()
            .any(|(symbol, _)| has_unproved_use(parsed, *symbol))
    {
        return None;
    }
    let calls = bindings
        .into_iter()
        .flat_map(|(symbol, prefix)| {
            parsed
                .scopes
                .symbol(symbol)
                .references
                .iter()
                .map(move |reference| {
                    let (call, suffix) = static_member_call(tree, reference.node?)?;
                    let mut path = prefix.clone();
                    path.extend(suffix);
                    Some(ReturnedMemberCall { call, path })
                })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(ReturnedBinding {
        factory_call: init,
        calls,
    })
}

/// Checks the factory call and its binding pattern without inferring callable identity.
fn factory_initializer(tree: &Tree, statement: NodeId) -> Option<(NodeId, NodeId)> {
    if tree.kind(statement) != "VariableDeclaration"
        || tree.text(statement, "kind") != Some("const")
    {
        return None;
    }
    let declarations = tree.list(statement, "declarations");
    let [Some(declarator)] = declarations.as_slice() else {
        return None;
    };
    let pattern = tree.child(*declarator, "id")?;
    let init = tree.inner(tree.child(*declarator, "init")?);
    if tree.kind(init) != "CallExpression"
        || tree
            .child(init, "callee")
            .map(|callee| tree.kind(tree.inner(callee)))
            != Some("Identifier")
    {
        return None;
    }
    Some((pattern, init))
}

/// Retains the factory result identity or the ordinary properties selected at binding.
fn selected_bindings(parsed: &Parsed, pattern: NodeId) -> Option<Vec<(SymbolId, Vec<String>)>> {
    let tree = &parsed.tree;
    match tree.kind(pattern) {
        "Identifier" => Some(vec![(
            parsed.scopes.symbol_at(tree.span(pattern).start)?,
            Vec::new(),
        )]),
        "ObjectPattern" => tree
            .list(pattern, "properties")
            .into_iter()
            .map(|property| selected_property(parsed, property?))
            .collect(),
        _ => None,
    }
}

/// A selected property must bind a plain identifier under an ordinary static key.
fn selected_property(parsed: &Parsed, property: NodeId) -> Option<(SymbolId, Vec<String>)> {
    let tree = &parsed.tree;
    if tree.kind(property) != "Property"
        || tree.flag(property, "computed")
        || tree.text(property, "kind") != Some("init")
        || lang::property_name(tree, property) == Some("__proto__")
    {
        return None;
    }
    let name = lang::property_name(tree, property)?.to_owned();
    let value = tree.child(property, "value")?;
    (tree.kind(value) == "Identifier")
        .then(|| {
            parsed
                .scopes
                .symbol_at(tree.span(value).start)
                .map(|symbol| (symbol, vec![name]))
        })
        .flatten()
}

/// Writes and value escapes rule out the entire returned binding before collecting its calls.
fn has_unproved_use(parsed: &Parsed, symbol: SymbolId) -> bool {
    parsed
        .scopes
        .symbol(symbol)
        .references
        .iter()
        .any(|reference| {
            reference.write
                || reference
                    .node
                    .is_none_or(|node| static_member_call(&parsed.tree, node).is_none())
        })
}

/// A binding read is the base of at least one non-computed member and the complete chain is called.
fn static_member_call(tree: &crate::lang::Tree, node: NodeId) -> Option<(NodeId, Vec<String>)> {
    let mut value = node;
    let mut path = Vec::new();
    loop {
        let parent = tree.outer_parent(value)?;
        if tree.kind(parent) == "MemberExpression"
            && !tree.flag(parent, "computed")
            && tree
                .child(parent, "object")
                .is_some_and(|object| tree.inner(object) == tree.inner(value))
        {
            path.push(crate::lang::member_name(tree, parent)?.to_owned());
            value = parent;
            continue;
        }
        return (!path.is_empty()
            && tree.kind(parent) == "CallExpression"
            && tree
                .child(parent, "callee")
                .is_some_and(|callee| tree.inner(callee) == tree.inner(value)))
        .then_some((parent, path));
    }
}

/// Resolve one path through the proved ordinary-property object tree.
pub(super) fn returned_leaf(parsed: &Parsed, object: NodeId, path: &[String]) -> Option<NodeId> {
    let tree = &parsed.tree;
    let mut value = object;
    for (index, name) in path.iter().enumerate() {
        if tree.kind(value) != "ObjectExpression" {
            return None;
        }
        let property = tree
            .list(value, "properties")
            .into_iter()
            .flatten()
            .find(|&property| crate::lang::property_name(tree, property) == Some(name.as_str()))?;
        value = tree.inner(tree.child(property, "value")?);
        if index + 1 != path.len() && tree.kind(value) != "ObjectExpression" {
            return None;
        }
    }
    tree.is_function(value).then_some(value)
}
