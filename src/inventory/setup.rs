//! Framework setup capabilities read from the owned tree and scopes.

use super::Setting;
use crate::framework::Dialect;
use crate::lang::{Declaration, Imported, Name, Parsed};

/// Whether a module can read framework setup utilities whose effects this inventory does not model.
/// This is deliberately a capability refusal, not a prediction of which calls are hoisted.
pub(crate) fn setup_access(parsed: &Parsed, setting: Setting) -> bool {
    imports(parsed, setting.dialect)
        || named_reexports(parsed, setting.dialect)
        || unresolved_names(parsed, setting.dialect)
}

/// Exclude the dialect's registrations and assertions from setup capability.
fn safe(dialect: &Dialect, name: &str) -> bool {
    dialect.registration(name).is_some()
        || dialect.assertions.iter().any(|entry| entry.name == name)
}

/// Whether a retained framework import can expose a setup utility.
fn imports(parsed: &Parsed, dialect: &Dialect) -> bool {
    let tree = &parsed.tree;
    for symbol in parsed.scopes.symbols() {
        let Declaration::Import {
            import,
            specifier,
            ref imported,
            ..
        } = parsed.scopes.symbol(symbol).declaration
        else {
            continue;
        };
        if tree.text(import, "importKind") == Some("type")
            || tree.text(specifier, "importKind") == Some("type")
        {
            continue;
        }
        if tree
            .child(import, "source")
            .and_then(|node| tree.text(node, "value"))
            .is_some_and(|source| dialect.is_api_module(source))
            && !matches!(imported, Imported::Named(name) if safe(dialect, name))
        {
            return true;
        }
    }
    false
}

/// Whether a retained named re-export can expose a framework setup utility.
fn named_reexports(parsed: &Parsed, dialect: &Dialect) -> bool {
    let tree = &parsed.tree;
    for statement in tree.list(tree.root(), "body").into_iter().flatten() {
        if tree.kind(statement) == "ExportNamedDeclaration"
            && tree.text(statement, "exportKind") != Some("type")
            && tree
                .child(statement, "source")
                .and_then(|node| tree.text(node, "value"))
                .is_some_and(|source| dialect.is_api_module(source))
            && tree
                .list(statement, "specifiers")
                .into_iter()
                .flatten()
                .any(|specifier| {
                    tree.text(specifier, "exportKind") != Some("type")
                        && tree.child(specifier, "local").is_none_or(|local| {
                            !safe(dialect, &crate::lang::export_name(tree, local))
                        })
                })
        {
            return true;
        }
    }
    false
}

/// Whether an unresolved reference can read a framework namespace outside the safe set.
fn unresolved_names(parsed: &Parsed, dialect: &Dialect) -> bool {
    let tree = &parsed.tree;
    tree.nodes().any(|node| {
        tree.kind(node) == "Identifier"
            && parsed.scopes.name_at(tree.span(node).start) == Some(Name::Reference(None))
            && tree.text(node, "name").is_some_and(|name| {
                dialect.namespaces.iter().any(|entry| entry.name == name) && !safe(dialect, name)
            })
    })
}
