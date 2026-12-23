//! Framework setup capabilities read from the owned tree and scopes.

use super::Setting;
use crate::framework::Dialect;
use crate::lang::{Declaration, Imported, Name, Parsed, SymbolId};

#[cfg(test)]
mod tests;

/// Whether a module can read framework setup utilities whose effects this inventory does not model.
/// This is deliberately a capability refusal, not a prediction of which calls are hoisted.
pub(crate) fn setup_access(parsed: &Parsed, setting: Setting) -> bool {
    capability(parsed, setting, false)
}

/// Remaining setup capability after the caller's existing receiver proof tracks mocking uses.
pub(super) fn with_tracked_mocking(parsed: &Parsed, setting: Setting) -> bool {
    capability(parsed, setting, true)
}

/// Classify imports without weakening unrelated setup capabilities or completeness checks.
fn capability(parsed: &Parsed, setting: Setting, tracked_mocking: bool) -> bool {
    imports(parsed, setting.dialect, tracked_mocking)
        || named_reexports(parsed, setting.dialect)
        || unresolved_names(parsed, setting.dialect)
}

/// Exclude the dialect's registrations and assertions from setup capability.
fn safe(dialect: &Dialect, name: &str) -> bool {
    dialect.registration(name).is_some()
        || dialect.assertions.iter().any(|entry| entry.name == name)
}

/// Whether a retained framework import can expose a setup utility.
fn imports(parsed: &Parsed, dialect: &Dialect, tracked_mocking: bool) -> bool {
    let tree = &parsed.tree;
    let implicit_emission = std::cell::OnceCell::new();
    for symbol in parsed.scopes.symbols() {
        let binding = parsed.scopes.symbol(symbol);
        let Declaration::Import {
            import,
            specifier,
            ref imported,
            ..
        } = binding.declaration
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
            && !matches!(imported, Imported::Named(name)
                if safe(dialect, name)
                    || (dialect.mocking_namespace.is_some_and(|mocking| dialect.namespace(name) == Some(mocking))
                        && mocking_binding(parsed, symbol, &implicit_emission, tracked_mocking)))
        {
            return true;
        }
    }
    false
}

/// A complete, unwritten mocking binding must have either no runtime reads or proved uses.
fn mocking_binding(
    parsed: &Parsed,
    symbol: SymbolId,
    implicit_emission: &std::cell::OnceCell<bool>,
    tracked: bool,
) -> bool {
    if parsed.parse_errors != 0 || !parsed.module_syntax_proved || parsed.scopes.reads_global_eval()
    {
        return false;
    }
    let binding = parsed.scopes.symbol(symbol);
    crate::lang::proof::unwritten(&parsed.scopes, symbol).is_some()
        && (tracked || !binding.references.iter().any(|reference| reference.value))
        // Emission can create reads that the ordinary reference flags do not record.
        // Keep these forms uncertain; scan once, only for an otherwise eligible import.
        && !*implicit_emission.get_or_init(|| {
            parsed.tree.nodes().any(|node| {
                matches!(
                    parsed.tree.kind(node),
                    "JSXElement" | "JSXFragment" | "Decorator"
                )
            })
        })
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
