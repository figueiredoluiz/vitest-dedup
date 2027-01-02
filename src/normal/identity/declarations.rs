//! Identities derived from declarations and their registration-time uses.

use super::exports::exported;
use super::{Normalizer, OBJECT};
use crate::lang::{bound_symbols, Declaration, Imported, NodeId, SymbolId, Tree};
use crate::normal::{digest, form};
use std::collections::HashMap;

impl Normalizer<'_> {
    /// Where a declaration sits: `m` at module level, `s` directly in a suite body, `None` inside a
    /// loop, a `catch` or any other function.
    fn level(&self, symbol: SymbolId) -> Option<&'static str> {
        let tree = self.tree;
        let node = self.scopes.declaration_node(symbol)?;
        for ancestor in std::iter::once(node).chain(tree.ancestors(node)) {
            match tree.kind(ancestor) {
                "ForStatement" | "ForInStatement" | "ForOfStatement" | "WhileStatement"
                | "DoWhileStatement" | "CatchClause" => return None,
                _ if tree.is_function(ancestor) && ancestor != node => {
                    return self.structure.suites.contains_key(&ancestor).then_some("s");
                }
                _ => {}
            }
        }
        Some("m")
    }

    /// The identity [`Self::external`] gives a symbol, by its declaration; `None` when it equals
    /// only itself.
    pub(super) fn declared(&mut self, symbol: SymbolId) -> Option<String> {
        if self.written_while_registering(symbol) {
            return None;
        }
        let level = self.level(symbol)?;
        match self.scopes.symbol(symbol).declaration.clone() {
            Declaration::Import {
                import, imported, ..
            } => self.import_identity(import, imported),
            Declaration::Variable(declarator) => self.variable_identity(symbol, declarator, level),
            Declaration::Function(function) => {
                Some(format!("fn:{level}:{}{OBJECT}", digest(&self.of(function))))
            }
            Declaration::Class(class) => {
                let name = self.scopes.symbol(symbol).name.clone();
                Some(format!("class:{level}:{name}:{}", digest(&self.of(class))))
            }
            Declaration::Other(_) => None,
        }
    }

    /// Names an import by the framework API, exported declaration or resolved module it denotes.
    fn import_identity(&self, import: NodeId, imported: Imported) -> Option<String> {
        let source = self
            .tree
            .child(import, "source")
            .and_then(|s| self.tree.text(s, "value"))?;
        let imported = match imported {
            Imported::Named(name) => name,
            Imported::Default => "default".to_owned(),
            Imported::Namespace => "*".to_owned(),
        };
        let dialect = self.setting.dialect;
        if dialect.is_api_module(source) {
            let canonical = dialect
                .registration(&imported)
                .map(|registration| registration.canonical)
                .or_else(|| dialect.namespace(&imported))
                .unwrap_or(&imported);
            return Some(format!("api:{canonical}"));
        }
        // What a project module exports is named the way its own declarations are, so
        // equal helpers in two modules are one identity. Inside such a module, its own
        // imports are named by where they resolve: one module deep, never a cycle. A
        // `?query` import loads another module than the file's own exports.
        if !self.shallow_imports && crate::lang::query(source).is_empty() {
            let identity = self
                .setting
                .exports
                .sources
                .resolve(self.path, source, self.setting.root)
                .and_then(|file| exported(&file, &imported, self.setting));
            if identity.is_some() {
                return identity;
            }
        }
        // Anything else is the file it resolves to (a stylesheet two test files name with
        // one spelling may be two files), or its spelling when it resolves to none.
        let module = self
            .setting
            .exports
            .sources
            .module_key(self.path, source, self.setting.root);
        Some(format!("import:{module}:{imported}"))
    }

    /// Names a variable by its binding pattern, initializer and registration-time uses.
    fn variable_identity(
        &mut self,
        symbol: SymbolId,
        declarator: NodeId,
        level: &str,
    ) -> Option<String> {
        let tree = self.tree;
        let name = self.scopes.symbol(symbol).name.clone();
        let declaration = tree.parent(declarator)?;
        let kind = tree
            .text(declaration, "kind")
            .unwrap_or_default()
            .to_owned();
        let id = tree.child(declarator, "id")?;
        let simple = tree.kind(id) == "Identifier";
        // A plain binding's pattern is its name, which the identity below already carries.
        let pattern = if simple { String::new() } else { self.of(id) };
        let init_node = tree.child(declarator, "init");
        let init = init_node.map(|init| self.of(init)).unwrap_or_default();
        let declared = digest(&format!("{pattern}={init}"));
        let position = bound_symbols(tree, self.scopes, id)
            .iter()
            .position(|bound| *bound == symbol)
            .unwrap_or(0);
        let constant = kind == "const";
        let primitive = init_node.is_some_and(|init| bounded_primitive(tree, init));
        if primitive && constant && simple {
            return Some(init);
        }
        // Statements outside test bodies that use the binding (`app.use(...)`, a component
        // that assigns it as a ref) are part of what it is when a test reads it.
        let uses = digest(&self.registration_uses(symbol));
        // Two `const`s that create nothing are their initializer; two that each create an
        // object (`vi.fn()`, `ref(0)`) are two objects, told apart by name and module.
        let creates = init_node.is_none_or(|init| form::creates(self, init));
        // One that allocates (`{}`, `[]`, a function) is one object; see [`OBJECT`].
        let allocates = init_node.is_some_and(|init| form::allocates(tree, init));
        let object = if allocates { OBJECT } else { "" };
        Some(match (constant, creates, simple) {
            (true, false, true) => format!("var:{level}:const:{declared}:{uses}{object}"),
            (true, false, false) => {
                format!("var:{level}:const:{declared}:{position}:{uses}{object}")
            }
            _ => format!(
                "var:{level}:{kind}:{name}:{declared}:{position}:{uses}:{}",
                self.path.display()
            ),
        })
    }

    /// The statement directly in a function body or the program that holds `node`.
    fn top_statement(&self, node: NodeId) -> Option<NodeId> {
        let tree = self.tree;
        let mut previous = node;
        for ancestor in tree.ancestors(node) {
            let body = match tree.kind(ancestor) {
                "Program" => true,
                "BlockStatement" => tree.parent(ancestor).is_some_and(|function| {
                    tree.is_function(function) && tree.child(function, "body") == Some(ancestor)
                }),
                // A concise arrow body is its own statement.
                _ => tree.is_function(ancestor) && tree.child(ancestor, "body") == Some(previous),
            };
            if body {
                return Some(previous);
            }
            previous = ancestor;
        }
        None
    }

    /// The normal forms of the statements outside test and hook bodies that reference `symbol`,
    /// other than its declaration and registrations, in source order, with `symbol` itself
    /// written as `self`.
    fn registration_uses(&mut self, symbol: SymbolId) -> String {
        let tree = self.tree;
        let declared = self
            .scopes
            .declaration_node(symbol)
            .map(|node| tree.span(node));
        let mut statements: Vec<NodeId> = Vec::new();
        for reference in &self.scopes.symbol(symbol).references {
            if self.structure.at_run_time(reference.span) {
                continue;
            }
            let Some(statement) = reference.node.and_then(|node| self.top_statement(node)) else {
                continue;
            };
            let span = tree.span(statement);
            // A registration that uses the binding (`myTest('a', ...)`) is a test, not a use.
            let registers = self
                .structure
                .run_time
                .iter()
                .any(|body| span.contains(*body))
                || self
                    .structure
                    .suites
                    .keys()
                    .any(|&suite| span.contains(tree.span(suite)));
            if registers
                || declared.is_some_and(|declared| span.contains(declared))
                || statements.contains(&statement)
            {
                continue;
            }
            statements.push(statement);
        }
        statements.sort_by_key(|&statement| tree.span(statement).start);
        let substitutions = HashMap::from([(symbol, "self".to_owned())]);
        statements
            .into_iter()
            .map(|statement| self.substituted(statement, substitutions.clone(), false))
            .collect::<Vec<_>>()
            .join(";")
    }
}

/// A primitive literal within the inline text limit can be written directly in each reader.
fn bounded_primitive(tree: &Tree, init: NodeId) -> bool {
    let init = tree.inner(init);
    ((tree.kind(init) == "Literal" && !form::allocates(tree, init))
        || (tree.kind(init) == "TemplateLiteral" && tree.list(init, "expressions").is_empty()))
        && crate::lang::limits::text_fits(tree, init)
}
