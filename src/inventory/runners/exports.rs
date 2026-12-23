//! Callable identity and export linkage over the owned runner AST.

use super::Refusal;
use crate::lang::{self, proof, Declaration, Name, NodeId, Parsed, SymbolId};
use std::collections::HashSet;

/// The export denotes a local function or a named re-export hop.
pub(super) enum Export {
    Here(NodeId),
    From(String, String),
}

/// Read an export's binding, refusing an ambiguous second result.
pub(super) fn exported(parsed: &Parsed, name: &str) -> Result<Export, Refusal> {
    let tree = &parsed.tree;
    let mut answer = None;
    for statement in tree.list(tree.root(), "body").into_iter().flatten() {
        if tree.text(statement, "exportKind") == Some("type") {
            continue;
        }
        let found = match tree.kind(statement) {
            "ExportDefaultDeclaration" if name == "default" => {
                Some(default_export(parsed, statement)?)
            }
            "ExportNamedDeclaration" => named_export(parsed, statement, name)?,
            _ => None,
        };
        if let Some(found) = found {
            if answer.is_some() {
                return Err(Refusal::Export);
            }
            answer = Some(found);
        }
    }
    answer.ok_or(Refusal::Export)
}

/// Resolves a default declaration at the point it is evaluated.
fn default_export(parsed: &Parsed, statement: NodeId) -> Result<Export, Refusal> {
    let tree = &parsed.tree;
    let declaration = tree
        .child(statement, "declaration")
        .ok_or(Refusal::Export)?;
    callable(parsed, declaration, Some(tree.span(statement).start)).map(Export::Here)
}

/// A matching runtime specifier takes precedence over the statement's declaration.
fn named_export(parsed: &Parsed, statement: NodeId, name: &str) -> Result<Option<Export>, Refusal> {
    let tree = &parsed.tree;
    let specifier = tree
        .list(statement, "specifiers")
        .into_iter()
        .flatten()
        .find(|&specifier| {
            tree.text(specifier, "exportKind") != Some("type")
                && tree
                    .child(specifier, "exported")
                    .is_some_and(|node| lang::export_name(tree, node) == name)
        });
    if let Some(specifier) = specifier {
        return specifier_export(parsed, statement, specifier).map(Some);
    }
    let Some(declaration) = tree.child(statement, "declaration") else {
        return Ok(None);
    };
    declared_export(parsed, declaration, name)
}

/// A runtime specifier either forwards to a new module or names a callable local binding.
fn specifier_export(
    parsed: &Parsed,
    statement: NodeId,
    specifier: NodeId,
) -> Result<Export, Refusal> {
    let tree = &parsed.tree;
    let local = tree.child(specifier, "local").ok_or(Refusal::Export)?;
    if let Some(source) = tree
        .child(statement, "source")
        .and_then(|node| tree.text(node, "value"))
    {
        return Ok(Export::From(
            source.to_owned(),
            lang::export_name(tree, local),
        ));
    }
    let symbol = parsed
        .scopes
        .top_level(&lang::export_name(tree, local))
        .ok_or(Refusal::Export)?;
    symbol_callable(parsed, symbol, None, &mut HashSet::new()).map(Export::Here)
}

/// Checks the implementation span or binding identity of a matching runtime declaration.
fn declared_export(
    parsed: &Parsed,
    declaration: NodeId,
    name: &str,
) -> Result<Option<Export>, Refusal> {
    let tree = &parsed.tree;
    let Some(symbol) = parsed.scopes.top_level(name) else {
        return Ok(None);
    };
    if tree.erased_declaration(declaration) {
        return Ok(None);
    }
    if tree.kind(declaration) == "FunctionDeclaration" {
        // A preceding erased declaration may own the representative span.
        let Some(id) = tree.child(declaration, "id") else {
            return Ok(None);
        };
        if parsed.scopes.name_at(tree.span(id).start) != Some(Name::Binding(Some(symbol))) {
            return Ok(None);
        }
        return callable(parsed, declaration, None).map(|function| Some(Export::Here(function)));
    }
    if tree
        .span(declaration)
        .contains(parsed.scopes.symbol(symbol).span)
    {
        return symbol_callable(parsed, symbol, None, &mut HashSet::new())
            .map(|function| Some(Export::Here(function)));
    }
    Ok(None)
}

/// Resolve a callable expression, without executing calls or treating objects as functions.
pub(crate) fn callable(
    parsed: &Parsed,
    node: NodeId,
    before: Option<u32>,
) -> Result<NodeId, Refusal> {
    let tree = &parsed.tree;
    let node = tree.inner(node);
    match tree.kind(node) {
        "FunctionDeclaration" | "FunctionExpression" | "ArrowFunctionExpression" => {
            if let Some(symbol) = tree
                .child(node, "id")
                .and_then(|id| parsed.scopes.symbol_at(tree.span(id).start))
            {
                immutable(parsed, symbol)?;
            }
            Ok(node)
        }
        "Identifier" => {
            let symbol = parsed
                .scopes
                .symbol_at(tree.span(node).start)
                .ok_or(Refusal::Callable)?;
            symbol_callable(parsed, symbol, before, &mut HashSet::new())
        }
        _ => Err(Refusal::Callable),
    }
}

/// Follow immutable local aliases once each; an import alias is not a local export definition.
fn symbol_callable(
    parsed: &Parsed,
    symbol: SymbolId,
    before: Option<u32>,
    active: &mut HashSet<SymbolId>,
) -> Result<NodeId, Refusal> {
    if active.len() >= 64 {
        return Err(Refusal::Limit);
    }
    if !active.insert(symbol) {
        return Err(Refusal::Callable);
    }
    immutable(parsed, symbol)?;
    let tree = &parsed.tree;
    match parsed.scopes.symbol(symbol).declaration {
        // An overloaded function is declared first by a signature; the call runs the
        // implementation, the one declaration of the name with a body.
        Declaration::Function(node) if tree.kind(node) == "TSDeclareFunction" => tree
            .nodes()
            .find(|&candidate| {
                tree.kind(candidate) == "FunctionDeclaration"
                    && tree.child(candidate, "id").is_some_and(|id| {
                        parsed.scopes.name_at(tree.span(id).start)
                            == Some(Name::Binding(Some(symbol)))
                    })
            })
            .ok_or(Refusal::Callable),
        Declaration::Function(node) => Ok(node),
        Declaration::Variable(node) => variable_callable(parsed, node, before, active),
        _ => Err(Refusal::Callable),
    }
}

/// A const must initialize before its own use and each alias must resolve in that order.
fn variable_callable(
    parsed: &Parsed,
    node: NodeId,
    before: Option<u32>,
    active: &mut HashSet<SymbolId>,
) -> Result<NodeId, Refusal> {
    let tree = &parsed.tree;
    if tree
        .parent(node)
        .and_then(|parent| tree.text(parent, "kind"))
        != Some("const")
        || before.is_some_and(|before| tree.span(node).start >= before)
    {
        return Err(Refusal::Callable);
    }
    let init = tree.inner(tree.child(node, "init").ok_or(Refusal::Callable)?);
    if tree.kind(init) == "Identifier" {
        let next = parsed
            .scopes
            .symbol_at(tree.span(init).start)
            .ok_or(Refusal::Callable)?;
        symbol_callable(parsed, next, Some(tree.span(node).start), active)
    } else {
        callable(parsed, init, before)
    }
}

/// A binding is [`proof::Immutable`], and no binding identifier repeats its span: a shorthand
/// pattern does, which this refuses although the kernel need not.
pub(crate) fn immutable(parsed: &Parsed, symbol: SymbolId) -> Result<(), Refusal> {
    proof::unwritten(&parsed.scopes, symbol).ok_or(Refusal::Callable)?;
    let declared = proof::declared(&parsed.tree, &parsed.scopes, symbol);
    if declared.occurrences != 1 {
        return Err(Refusal::Callable);
    }
    proof::immutable(&parsed.scopes, symbol, declared)
        .map(drop)
        .ok_or(Refusal::Callable)
}
