//! Identities shared across modules by following their owned export declarations.

use super::Normalizer;
use crate::lang::{bound_symbols, export_name, NodeId, Scopes, SymbolId, Tree};
use crate::normal::{digest, Setting, Structure};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// The identity of what `file` exports as `name`, followed through re-exports; `None` when it is
/// not a declaration this names, or the re-exports cycle without reaching one.
pub(super) fn exported(file: &Path, name: &str, setting: Setting) -> Option<String> {
    let key = (file.to_path_buf(), name.to_owned());
    if let Some(known) = setting.exports.known.borrow().get(&key) {
        return known.clone();
    }
    let confined_before = crate::lang::confinement_refusals();
    let traversal_before = crate::lang::traversal_refusals();
    let found = export_of(file, name, setting);
    // Revisit the dependency after an incomplete resolution instead of retaining its identity.
    if crate::lang::confinement_refusals() == confined_before
        && crate::lang::traversal_refusals() == traversal_before
    {
        setting
            .exports
            .known
            .borrow_mut()
            .insert(key, found.clone());
    }
    found
}

/// Follows re-exports from `file`'s `name` to the module that declares it and names the
/// declaration there. A re-export chain is a lookup, not a walk: one that cycles reaches no
/// declaration from any of its entries.
fn export_of(file: &Path, name: &str, setting: Setting) -> Option<String> {
    let mut at = (file.to_path_buf(), name.to_owned());
    let mut visited: HashSet<(PathBuf, String)> = HashSet::new();
    while visited.insert(at.clone()) {
        let (file, name) = &at;
        let source = setting.exports.sources.read(file)?;
        let parsed = crate::lang::parse(file, &source).ok()?;
        match declaration_of(file, name, &parsed, setting)? {
            Export::Named(identity) => return identity,
            Export::Reexport(next) => at = next,
        }
    }
    None
}

/// What a module's export is: named here, or re-exported from another module.
enum Export {
    /// Declared in this module: its identity, `None` when it equals only itself.
    Named(Option<String>),
    /// Re-exported from another module under a name.
    Reexport((PathBuf, String)),
}

/// What `file` (parsed as `parsed`) exports as `name`; `None` when it exports no such name.
fn declaration_of(
    file: &Path,
    name: &str,
    parsed: &crate::lang::Parsed,
    setting: Setting,
) -> Option<Export> {
    let structure = Structure::default();
    let mut normalizer = Normalizer::new(file, parsed, setting, &structure);
    normalizer.shallow_imports = true;
    let tree = &parsed.tree;
    let scopes = &parsed.scopes;
    for statement in tree.list(tree.root(), "body").into_iter().flatten() {
        let symbol = match (tree.kind(statement), name) {
            ("ExportNamedDeclaration", _) => {
                if let Some(source) = tree
                    .child(statement, "source")
                    .and_then(|s| tree.text(s, "value"))
                {
                    let Some(specifier) = export_specifier(tree, statement, name) else {
                        continue;
                    };
                    let target = setting
                        .exports
                        .sources
                        .resolve(file, source, setting.root)?;
                    let local = export_name(tree, tree.child(specifier, "local")?);
                    return Some(Export::Reexport((target, local)));
                }
                local_export_symbol(tree, scopes, statement, name)
            }
            ("ExportDefaultDeclaration", "default") => {
                let declaration = tree.child(statement, "declaration")?;
                return Some(Export::Named(Some(format!(
                    "export-default:{}",
                    digest(&normalizer.of(declaration))
                ))));
            }
            _ => None,
        };
        if let Some(symbol) = symbol {
            let identity = normalizer.external(symbol);
            return Some(Export::Named(
                (!identity.starts_with("sym:")).then_some(identity),
            ));
        }
    }
    None
}

/// A named export can declare its binding directly or refer to a top-level binding.
fn local_export_symbol(
    tree: &Tree,
    scopes: &Scopes,
    statement: NodeId,
    name: &str,
) -> Option<SymbolId> {
    let declared = tree
        .child(statement, "declaration")
        .and_then(|declaration| match tree.kind(declaration) {
            "FunctionDeclaration" | "ClassDeclaration" => tree
                .child(declaration, "id")
                .filter(|id| tree.text(*id, "name") == Some(name))
                .and_then(|id| scopes.symbol_at(tree.span(id).start)),
            "VariableDeclaration" => tree
                .list(declaration, "declarations")
                .into_iter()
                .flatten()
                .filter_map(|declarator| tree.child(declarator, "id"))
                .flat_map(|id| bound_symbols(tree, scopes, id))
                .find(|symbol| scopes.symbol(*symbol).name == name),
            _ => None,
        });
    declared.or_else(|| {
        export_specifier(tree, statement, name)
            .and_then(|specifier| tree.child(specifier, "local"))
            .and_then(|local| scopes.top_level(&export_name(tree, local)))
    })
}

/// Finds the first specifier advertised under this name, before reading its local binding.
fn export_specifier(tree: &Tree, statement: NodeId, name: &str) -> Option<NodeId> {
    tree.list(statement, "specifiers")
        .into_iter()
        .flatten()
        .find(|&specifier| {
            tree.child(specifier, "exported")
                .is_some_and(|exported| export_name(tree, exported) == name)
        })
}
