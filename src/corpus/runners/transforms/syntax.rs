//! Syntax and binding proofs consumed by derived runner transforms.

use super::*;

/// Resolve one immutable same-module callable or const alias.
pub(super) fn local_callable(parsed: &Parsed, identifier: NodeId, depth: usize) -> Option<NodeId> {
    if depth == 0 {
        return None;
    }
    inventory::runners::callable(parsed, identifier, None).ok()
}

/// Resolve one immutable first-party import, following only plain `const` identifier aliases.
pub(super) fn imported_callable(
    parsed: &Parsed,
    identifier: NodeId,
    depth: usize,
) -> Option<(NodeId, Imported)> {
    if depth == 0 {
        return None;
    }
    let tree = &parsed.tree;
    let symbol = parsed.scopes.symbol_at(tree.span(identifier).start)?;
    lang::proof::unwritten(&parsed.scopes, symbol)?;
    let binding = parsed.scopes.symbol(symbol);
    if matches!(binding.declaration, Declaration::Variable(_)) {
        inventory::runners::immutable(parsed, symbol).ok()?;
    }
    match &binding.declaration {
        Declaration::Import {
            import, imported, ..
        } => Some((*import, imported.clone())),
        Declaration::Variable(declarator) => {
            let alias = initialized_const_alias(parsed, *declarator)?;
            imported_callable(parsed, alias, depth - 1)
        }
        _ => None,
    }
}

fn initialized_const_alias(parsed: &Parsed, declarator: NodeId) -> Option<NodeId> {
    let tree = &parsed.tree;
    let declaration = tree.parent(declarator)?;
    if tree.text(declaration, "kind") != Some("const") {
        return None;
    }
    let init = tree.inner(tree.child(declarator, "init")?);
    let next = parsed.scopes.symbol_at(tree.span(init).start)?;
    if let Declaration::Variable(next_declaration) = parsed.scopes.symbol(next).declaration {
        if tree.span(next_declaration).start >= tree.span(declarator).start {
            return None;
        }
    }
    (tree.kind(init) == "Identifier").then_some(init)
}

/// The outer registration call when an identifier is the inner call in `alias(test)(...)`.
pub(in crate::corpus::runners) fn transformation_reference(
    tree: &crate::lang::Tree,
    identifier: NodeId,
) -> Option<NodeId> {
    let transform = tree.parent(identifier)?;
    if tree.kind(transform) != "CallExpression"
        || !tree
            .child(transform, "callee")
            .is_some_and(|callee| tree.inner(callee) == tree.inner(identifier))
    {
        return None;
    }
    tree.parent(transform).filter(|registration| {
        tree.kind(*registration) == "CallExpression"
            && tree
                .child(*registration, "callee")
                .is_some_and(|callee| tree.inner(callee) == tree.inner(transform))
    })
}

/// The sole expression returned by a transformation helper.
fn returned_expression(tree: &crate::lang::Tree, function: NodeId) -> Option<NodeId> {
    let body = tree.inner(tree.child(function, "body")?);
    if tree.kind(body) != "BlockStatement" {
        return Some(body);
    }
    let statements = inventory::runners::runtime_statements(tree, body);
    let [statement] = statements.as_slice() else {
        return None;
    };
    (tree.kind(*statement) == "ReturnStatement")
        .then(|| tree.child(*statement, "argument"))
        .flatten()
        .map(|node| tree.inner(node))
}

pub(super) struct Condition<'a> {
    pub node: NodeId,
    pub name: &'a str,
    pub enabling: bool,
}

/// Read the identifier invoking a transform after proving the supplied framework test API.
pub(super) fn registration_transform(
    parsed: &Parsed,
    dialect: &crate::framework::Dialect,
    call: NodeId,
) -> Option<NodeId> {
    let tree = &parsed.tree;
    let arguments = tree.list(call, "arguments");
    if arguments.len() != 2
        || !arguments[1].is_some_and(|callback| tree.is_function(tree.inner(callback)))
    {
        return None;
    }
    let transform_call = tree.inner(tree.child(call, "callee")?);
    if tree.kind(transform_call) != "CallExpression" {
        return None;
    }
    let supplied = tree.list(transform_call, "arguments");
    let [Some(api)] = supplied.as_slice() else {
        return None;
    };
    proved_test_argument(parsed, dialect, *api)?;
    let transform = tree.inner(tree.child(transform_call, "callee")?);
    if tree.kind(transform) != "Identifier" {
        return None;
    }
    Some(transform)
}

pub(super) fn transformation_return(
    parsed: &Parsed,
    function: NodeId,
) -> Option<(SymbolId, NodeId)> {
    let tree = &parsed.tree;
    let params = tree.list(function, "params");
    let [Some(parameter)] = params.as_slice() else {
        return None;
    };
    if tree.kind(*parameter) != "Identifier" {
        return None;
    }
    let parameter = parsed.scopes.symbol_at(tree.span(*parameter).start)?;
    let returned = returned_expression(tree, function)?;
    Some((parameter, returned))
}

pub(super) fn transform_condition<'a>(
    parsed: &'a Parsed,
    dialect: &crate::framework::Dialect,
    returned: NodeId,
    parameter: SymbolId,
) -> Option<Condition<'a>> {
    let tree = &parsed.tree;
    let returned = tree.inner(returned);
    if tree.kind(returned) != "CallExpression" {
        return None;
    }
    let name = parameter_member(parsed, returned, parameter)?;
    let enabling = match dialect.chain_member(name) {
        Some(crate::framework::Chain::RunWhen) => true,
        Some(crate::framework::Chain::SkipWhen) => false,
        _ => return None,
    };
    let conditions = tree.list(returned, "arguments");
    let [Some(condition)] = conditions.as_slice() else {
        return None;
    };
    Some(Condition {
        node: *condition,
        name,
        enabling,
    })
}

fn proved_test_argument(
    parsed: &Parsed,
    dialect: &crate::framework::Dialect,
    api: NodeId,
) -> Option<()> {
    let tree = &parsed.tree;
    let api = tree.inner(api);
    if tree.kind(api) != "Identifier" {
        return None;
    }
    let api_symbol = parsed.scopes.symbol_at(tree.span(api).start)?;
    let Declaration::Import {
        import,
        ref imported,
        ..
    } = parsed.scopes.symbol(api_symbol).declaration
    else {
        return None;
    };
    let specifier = tree
        .child(import, "source")
        .and_then(|source| tree.text(source, "value"))?;
    let imported = match imported {
        Imported::Named(name) => name.as_str(),
        Imported::Default | Imported::Namespace => return None,
    };
    if !dialect.is_api_module(specifier)
        || dialect.registration(imported)?.registers != Registers::Test
    {
        return None;
    }
    Some(())
}

fn parameter_member(parsed: &Parsed, call: NodeId, parameter: SymbolId) -> Option<&str> {
    let tree = &parsed.tree;
    let callee = tree.inner(tree.child(call, "callee")?);
    if tree.kind(callee) != "MemberExpression" || tree.flag(callee, "computed") {
        return None;
    }
    let object = tree.inner(tree.child(callee, "object")?);
    if tree.kind(object) != "Identifier"
        || parsed.scopes.symbol_at(tree.span(object).start) != Some(parameter)
    {
        return None;
    }
    crate::lang::member_name(tree, callee)
}

pub(super) fn supported_transform_header(parsed: &Parsed, function: NodeId) -> bool {
    let tree = &parsed.tree;
    !(tree.flag(function, "async")
        || tree.flag(function, "generator")
        || tree
            .child(function, "body")
            .is_some_and(|body| crate::lang::uses_receiver(tree, &parsed.scopes, body)))
}
