//! From oxc's AST and semantic analysis to the owned [`Tree`] and [`Scopes`].

use super::scopes::{Declaration, Imported, Name, Reference, Scopes, Symbol, SymbolId};
use super::tree::{NodeId, Span, Tree};
use super::{EmitOptions, Parsed, Refusal};
use oxc_allocator::Allocator;
use oxc_ast::ast::{ModuleExportName, Program, Statement};
use oxc_ast::AstKind;
use oxc_ast_visit::Visit;
use oxc_parser::Parser;
use oxc_semantic::{Semantic, SemanticBuilder};
use oxc_span::{GetSpan, SourceType};
use serde::Deserialize;
use std::borrow::Cow;
use std::collections::HashMap;
use std::path::Path;

/// Preserve the original admission for small module-syntax candidates.
const SMALL_MODULE_SYNTAX_NODES: usize = 1024;
/// Bound width-dependent checker work independently of ancestor walks.
const MAX_MODULE_SYNTAX_NODES: usize = 4096;
/// Larger candidates must fit node, ancestor and repeated-list visits before syntax checking.
const MAX_MODULE_SYNTAX_WORK: usize = 65_536;
/// Pairwise name diagnostics cost at most the square of this total UTF-8 byte allowance.
const MAX_MODULE_SYNTAX_NAME_BYTES: usize = 1024;

/// Parses `source` and builds its owned tree and scopes.
pub(super) fn parse(
    path: &Path,
    source: &str,
    emit: &EmitOptions,
    bundled_config: bool,
) -> Result<Parsed, Refusal> {
    let source_type = SourceType::from_path(path).map_err(|_| Refusal::UnsupportedSource)?;
    if super::limits::parse_refusal(source).is_some() {
        return Err(Refusal::SourceLimit);
    }
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, source, source_type).parse();
    if parsed.fatal_error {
        return Err(Refusal::Fatal);
    }
    let program = &parsed.program;
    if bundled_config && !config_syntax_fits(program) {
        return Err(Refusal::SourceLimit);
    }
    let json = program.to_estree_json(true, false);
    // The preflight above bounds how deep the tree nests, so serde's own depth limit, far below
    // what that admits, is lifted.
    let json = spell_lone_surrogates(&json);
    let mut deserializer = serde_json::Deserializer::from_str(&json);
    deserializer.disable_recursion_limit();
    let value = serde_json::Value::deserialize(&mut deserializer).map_err(|_| Refusal::Fatal)?;
    let tree = Tree::from_json(value).ok_or(Refusal::Fatal)?;
    // Vite's source transform skips .cts, while its config bundler handles it. The parser
    // leaves regex patterns unchecked.
    let check_module_syntax = parsed.diagnostics.is_empty()
        && (bundled_config || path.extension().is_none_or(|extension| extension != "cts"))
        && module_syntax_within_budget(&tree, program.source_type)
        && tree.nodes().all(|node| match tree.kind(node) {
            "ImportDeclaration"
            | "ExportAllDeclaration"
            | "ExportNamedDeclaration"
            | "ExportDefaultDeclaration" => tree.parent(node) == Some(tree.root()),
            "Literal" => super::completion::primitive(&tree, node),
            "Decorator" | "ImportExpression" => false,
            "ClassDeclaration" | "ClassExpression" => tree.child(node, "superClass").is_none(),
            // Supported runtimes may reject resource declarations even in uncalled callbacks.
            "VariableDeclaration" => {
                !matches!(tree.text(node, "kind"), Some("using" | "await using"))
            }
            _ => true,
        });
    let checked = SemanticBuilder::new()
        .with_build_nodes(true)
        .with_check_syntax_error(check_module_syntax)
        .build(program);
    // ESTree represents absent and empty specifier and attribute lists alike.
    let mut bare_imports = Vec::new();
    let module_syntax_proved = check_module_syntax
        && checked.diagnostics.is_empty()
        && module_syntax_scopes_proved(&tree, &checked.semantic)
        && program.body.iter().all(|statement| match statement {
            Statement::ImportDeclaration(import) => {
                if import.specifiers.is_none() {
                    bare_imports.push(import.span.start);
                }
                import.phase.is_none() && import.with_clause.is_none()
            }
            Statement::ExportAllDeclaration(export) => export.with_clause.is_none(),
            Statement::ExportFromDeclaration(export) => export.with_clause.is_none(),
            _ => true,
        });
    if !module_syntax_proved {
        bare_imports.clear();
    }
    let semantic = checked.semantic;
    let scopes = scopes(&semantic, &tree);
    let jsx_imports = if source_type.is_typescript() && source_type.is_jsx() {
        jsx_imports(program, &semantic, &tree, emit)
    } else {
        [None, None]
    };
    Ok(Parsed {
        tree,
        scopes,
        typescript: source_type.is_typescript(),
        jsx_imports,
        parse_errors: parsed.diagnostics.len(),
        module_syntax_proved,
        #[cfg(test)]
        syntax_check_attempted: check_module_syntax,
        bare_imports,
    })
}

/// Bound the configuration proof's owned allocation using the borrowed AST. The ordinary
/// source and nesting limits already bound this allocation-free walk.
fn config_syntax_fits(program: &Program<'_>) -> bool {
    struct Count(usize);

    impl<'a> Visit<'a> for Count {
        /// Charge each visited syntax node.
        fn enter_node(&mut self, _node: AstKind<'a>) {
            self.0 += 1;
        }
    }

    let mut count = Count(0);
    count.visit_program(program);
    count.0 <= MAX_MODULE_SYNTAX_NODES
}

/// Wider syntax evidence needs module grammar without TypeScript declaration merging.
fn module_syntax_scopes_proved(tree: &Tree, semantic: &Semantic<'_>) -> bool {
    if tree.nodes().nth(SMALL_MODULE_SYNTAX_NODES).is_none() {
        return true;
    }
    let scoping = semantic.scoping();
    semantic.source_type().is_module()
        && scoping
            .symbol_ids()
            .all(|symbol| scoping.symbol_redeclarations(symbol).is_empty())
}

/// Bound the early-error checker's input without refusing shallow modules solely for width.
/// The preflight stops when its allowance runs out and retains no per-node state.
fn module_syntax_within_budget(tree: &Tree, source_type: SourceType) -> bool {
    if tree.nodes().nth(SMALL_MODULE_SYNTAX_NODES).is_none() {
        return true;
    }
    let width = tree.nodes().take(MAX_MODULE_SYNTAX_NODES + 1).count();
    if width > MAX_MODULE_SYNTAX_NODES || !source_type.is_module() {
        return false;
    }
    let mut work = MAX_MODULE_SYNTAX_WORK;
    let mut names = MAX_MODULE_SYNTAX_NAME_BYTES;
    tree.nodes().all(|node| {
        // TypeScript's semantic checks do not validate runtime export uniqueness.
        if source_type.is_typescript()
            && matches!(
                tree.kind(node),
                "ExportNamedDeclaration"
                    | "ExportDefaultDeclaration"
                    | "ExportAllDeclaration"
                    | "TSExportAssignment"
            )
            && !tree.erased_declaration(node)
        {
            return false;
        }
        // Each site can rescan parameters, statements or class elements; width bounds each.
        if tree.text(node, "directive").is_some()
            || matches!(
                tree.kind(node),
                "TSModuleDeclaration" | "TSQualifiedName" | "PrivateIdentifier"
            )
        {
            let Some(left) = work.checked_sub(width) else {
                return false;
            };
            work = left;
        }
        // These unsupported modifiers can copy their type's source into each diagnostic.
        if matches!(
            tree.kind(node),
            "TSJSDocNullableType" | "TSJSDocNonNullableType" | "TSJSDocUnknownType"
        ) {
            return false;
        }
        if let Some(name) = tree.text(node, "name") {
            let Some(left) = names.checked_sub(name.len()) else {
                return false;
            };
            names = left;
        }
        std::iter::once(node).chain(tree.ancestors(node)).all(|_| {
            if work == 0 {
                return false;
            }
            work -= 1;
            true
        })
    })
}

/// The imported bindings referenced by an implicit JSX factory or fragment identifier.
fn jsx_imports(
    program: &Program<'_>,
    semantic: &Semantic<'_>,
    tree: &Tree,
    emit: &EmitOptions,
) -> [Option<SymbolId>; 2] {
    let jsx = emit.jsx.as_deref();
    let mut automatic = matches!(jsx, Some("react-jsx" | "react-jsxdev"));
    let mut factory = ("React.createElement", false);
    let mut fragment = ("React.Fragment", false);
    if jsx == Some("react") {
        factory.0 = emit.factory.as_deref().unwrap_or(factory.0);
        fragment.0 = emit.fragment.as_deref().unwrap_or(fragment.0);
    }
    let first = program
        .body
        .first()
        .map_or(program.span.end, |statement| statement.span().start);
    for comment in program
        .comments
        .iter()
        .take_while(|comment| comment.span.end <= first)
    {
        let contents = comment.content_span();
        let Some(body) = program
            .source_text
            .get(contents.start as usize..contents.end as usize)
        else {
            continue;
        };
        let mut words = body.split_whitespace();
        while let Some(word) = words.next() {
            match (word.trim_start_matches('*'), words.clone().next()) {
                ("@jsxRuntime", Some("automatic")) => automatic = true,
                ("@jsxRuntime", Some("classic")) => automatic = false,
                ("@jsx", Some(name)) => factory = (name, true),
                ("@jsxFrag", Some(name)) => fragment = (name, true),
                _ => {}
            }
        }
    }
    if automatic {
        return [None, None];
    }
    let scoping = semantic.scoping();
    let find_import = |(factory, pragma): (&str, bool), fragments_only: bool| {
        let root = factory.split('.').next()?.into();
        let symbol = scoping.get_root_binding(root)?;
        if !scoping.symbol_flags(symbol).is_import() {
            return None;
        }
        semantic
            .nodes()
            .iter()
            .any(|node| {
                let kind = node.kind();
                (matches!(kind, AstKind::JSXFragment(_))
                    || (!fragments_only && matches!(kind, AstKind::JSXElement(_))))
                    && (pragma || scoping.find_binding(node.scope_id(), root) == Some(symbol))
                    && tree
                        .find(span(kind.span()), &["JSXElement", "JSXFragment"])
                        .is_some_and(|jsx| {
                            !tree
                                .ancestors(jsx)
                                .any(|parent| tree.erased_declaration(parent))
                        })
            })
            .then_some(owned(symbol))
    };
    [find_import(factory, false), find_import(fragment, true)]
}

/// The owned span of an oxc span.
fn span(span: oxc_span::Span) -> Span {
    Span {
        start: span.start,
        end: span.end,
    }
}

/// The owned scopes of `semantic`, with declarations and references located in `tree`.
fn scopes(semantic: &Semantic, tree: &Tree) -> Scopes {
    let scoping = semantic.scoping();
    let nodes = semantic.nodes();
    let mut names = HashMap::new();
    let mut global_eval = false;
    for node in nodes.iter() {
        match node.kind() {
            AstKind::IdentifierReference(reference) => {
                let symbol = reference
                    .reference_id
                    .get()
                    .and_then(|id| scoping.get_reference(id).symbol_id());
                global_eval |= symbol.is_none() && reference.name.as_str() == "eval";
                names.insert(reference.span.start, Name::Reference(symbol.map(owned)));
            }
            AstKind::BindingIdentifier(binding) => {
                names.insert(
                    binding.span.start,
                    Name::Binding(binding.symbol_id.get().map(owned)),
                );
            }
            _ => {}
        }
    }
    let builtins = may_replace_builtins(tree, &names);
    let root = scoping.root_scope_id();
    let mut top_level = HashMap::new();
    let symbols = scoping
        .symbol_ids()
        .map(|symbol| {
            let binding = span(scoping.symbol_span(symbol));
            let name = scoping.symbol_name(symbol).to_owned();
            let is_top = scoping.symbol_scope_id(symbol) == root;
            if is_top {
                top_level.entry(name.clone()).or_insert(owned(symbol));
            }
            let references = scoping
                .get_resolved_reference_ids(symbol)
                .iter()
                .map(|&id| {
                    let reference = scoping.get_reference(id);
                    let at = span(nodes.kind(reference.node_id()).span());
                    Reference {
                        node: tree.find(at, &["Identifier", "JSXIdentifier"]),
                        span: at,
                        write: reference.is_write(),
                        value: reference.flags().is_value(),
                    }
                })
                .collect();
            let declaration = declaration(
                nodes.kind(scoping.symbol_declaration(symbol)),
                binding,
                tree,
            );
            Symbol {
                name,
                span: binding,
                declaration,
                references,
                top_level: is_top,
            }
        })
        .collect();
    Scopes {
        symbols,
        names,
        top_level,
        global_eval,
        builtins,
        receivers: Default::default(),
    }
}

/// Member names through which code reaches a built-in prototype, or the constructors holding one.
const PROTOTYPE_ROUTES: [&str; 6] = [
    "prototype",
    "__proto__",
    "constructor",
    "getPrototypeOf",
    "String",
    "Function",
];

/// Whether the module may replace a built-in method: it names a prototype route as a member or a
/// destructured key, computes a member name or a destructured key, passes `'prototype'` or
/// `'__proto__'` as an argument, uses the global `String` as a value, or reaches `Reflect`, code
/// built from text, or the global object. `Object` reflection with a built string, `with` (outside
/// a module), and code another module runs (an import, `node:vm`, a setup file) can still replace
/// one unseen.
fn may_replace_builtins(tree: &Tree, names: &HashMap<u32, Name>) -> bool {
    let global = |node: NodeId, name: &str| {
        tree.kind(node) == "Identifier"
            && tree.text(node, "name") == Some(name)
            && names.get(&tree.span(node).start) == Some(&Name::Reference(None))
    };
    let string = |node: NodeId| match tree.field_of(node, "value") {
        super::Field::Value(serde_json::Value::String(text)) if tree.kind(node) == "Literal" => {
            Some(text.as_str())
        }
        _ => None,
    };
    tree.nodes().any(|node| match tree.kind(node) {
        "ObjectPattern" => tree
            .list(node, "properties")
            .into_iter()
            .flatten()
            .any(|property| {
                tree.kind(property) == "Property"
                    && (tree.flag(property, "computed")
                        || tree.child(property, "key").is_some_and(|key| {
                            tree.text(key, "name")
                                .or_else(|| string(key))
                                .is_some_and(|name| PROTOTYPE_ROUTES.contains(&name))
                        }))
            }),
        "CallExpression" | "NewExpression" => tree
            .list(node, "arguments")
            .into_iter()
            .flatten()
            .any(|argument| matches!(string(argument), Some("prototype" | "__proto__"))),
        "MemberExpression" => {
            let Some(property) = tree.child(node, "property") else {
                return true;
            };
            let name = if tree.flag(node, "computed") {
                match tree.field_of(property, "value") {
                    _ if tree.kind(property) != "Literal" => return true,
                    super::Field::Value(serde_json::Value::String(name)) => Some(name.as_str()),
                    super::Field::Value(serde_json::Value::Number(_)) => None,
                    _ => return true,
                }
            } else {
                tree.text(property, "name")
            };
            name.is_some_and(|name| PROTOTYPE_ROUTES.contains(&name))
        }
        "Identifier" if global(node, "String") => {
            // `String(value)` and `String.raw` reach no prototype; the constructor as a value may.
            let parent = tree.outer_parent(node);
            !parent.is_some_and(|parent| {
                let callee = tree.kind(parent) == "CallExpression"
                    && tree.child(parent, "callee").map(|c| tree.inner(c)) == Some(node);
                let object = tree.kind(parent) == "MemberExpression"
                    && tree.child(parent, "object").map(|o| tree.inner(o)) == Some(node);
                callee || object
            })
        }
        "Identifier" => [
            "Function",
            "globalThis",
            "global",
            "window",
            "self",
            "eval",
            "Reflect",
        ]
        .iter()
        .any(|name| global(node, name)),
        "ImportExpression" => true,
        _ => false,
    })
}

/// The owned id of an oxc symbol: the same index.
fn owned(symbol: oxc_semantic::SymbolId) -> SymbolId {
    SymbolId(symbol.index() as u32)
}

/// What `kind`, the declaration oxc records for a symbol bound at `binding`, is in `tree`.
fn declaration(kind: AstKind, binding: Span, tree: &Tree) -> Declaration {
    let found = |at: oxc_span::Span, kinds: &[&str]| tree.find(span(at), kinds);
    let other = || Declaration::Other(tree.find(binding, &["Identifier"]));
    let import = |at: oxc_span::Span, specifier_kind: &str, imported: Imported| {
        found(at, &[specifier_kind])
            .and_then(|specifier| {
                let import = tree.parent(specifier)?;
                Some(Declaration::Import {
                    import,
                    specifier,
                    imported,
                })
            })
            .unwrap_or_else(other)
    };
    match kind {
        AstKind::VariableDeclarator(declarator) => found(declarator.span, &["VariableDeclarator"])
            .map_or_else(other, Declaration::Variable),
        AstKind::Function(function) => found(
            function.span,
            &[
                "FunctionDeclaration",
                "FunctionExpression",
                "TSDeclareFunction",
                "TSEmptyBodyFunctionExpression",
            ],
        )
        .map_or_else(other, Declaration::Function),
        AstKind::Class(class) => found(class.span, &["ClassDeclaration", "ClassExpression"])
            .map_or_else(other, Declaration::Class),
        AstKind::ImportSpecifier(specifier) => import(
            specifier.span,
            "ImportSpecifier",
            Imported::Named(export_name(&specifier.imported)),
        ),
        AstKind::ImportDefaultSpecifier(specifier) => {
            import(specifier.span, "ImportDefaultSpecifier", Imported::Default)
        }
        AstKind::ImportNamespaceSpecifier(specifier) => import(
            specifier.span,
            "ImportNamespaceSpecifier",
            Imported::Namespace,
        ),
        _ => other(),
    }
}

/// The name an import or export specifier spells.
fn export_name(name: &ModuleExportName) -> String {
    match name {
        ModuleExportName::IdentifierName(id) => id.name.to_string(),
        ModuleExportName::IdentifierReference(id) => id.name.to_string(),
        ModuleExportName::StringLiteral(literal) => {
            super::js_text::string_text(literal).into_owned()
        }
    }
}

/// Encode JSON string contents before serde reads them: it rejects lone surrogates. Escape the
/// introducer even in strings without surrogates, so literal replacement text cannot collide.
pub(super) fn spell_lone_surrogates(json: &str) -> Cow<'_, str> {
    if !json.contains("\\ud")
        && !json.contains("\\uD")
        && !json.contains("\\uf")
        && !json.contains("\\uF")
        && !json.contains('\u{fffd}')
    {
        return Cow::Borrowed(json);
    }
    let unit = |at: usize| -> Option<u16> {
        let digits = json.get(at..at + 6)?;
        let hex = digits.strip_prefix("\\u")?;
        u16::from_str_radix(hex, 16).ok()
    };
    let mut out = String::with_capacity(json.len());
    let mut index = 0;
    while index < json.len() {
        let rest = &json[index..];
        let Some(slash) = rest.find('\\') else {
            out.push_str(&super::text::from_utf8(rest));
            break;
        };
        out.push_str(&super::text::from_utf8(&rest[..slash]));
        index += slash;
        match unit(index) {
            Some(0xD800..=0xDBFF) if matches!(unit(index + 6), Some(0xDC00..=0xDFFF)) => {
                out.push_str(&json[index..index + 12]);
                index += 12;
            }
            Some(lone @ (0xD800..=0xDFFF | 0xFFFD)) => {
                out.push_str(&format!("\u{FFFD}{lone:04x}"));
                index += 6;
            }
            _ => {
                // Any other escape is two bytes (`\\`, `\"`, `\n`) or a `\u` escape copied whole.
                let length = if json[index + 1..].starts_with('u') {
                    6
                } else {
                    2
                };
                let end = (index + length).min(json.len());
                out.push_str(&json[index..end]);
                index = end;
            }
        }
    }
    Cow::Owned(out)
}
