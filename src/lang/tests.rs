use super::build::spell_lone_surrogates;
use super::{parse, resolve, resolve_file, Declaration, Imported, Lines, Name, Parsed, Refusal};
use std::fs;
use std::path::{Path, PathBuf};

fn parsed(source: &str) -> Parsed {
    parse(Path::new("a.test.ts"), source).expect("parses")
}

/// A flat configuration can exceed the syntax limit while fitting the source byte limit.
#[test]
fn bundled_configuration_refuses_width_before_owned_conversion() {
    for source in [
        format!("export default {{}};{}", ";".repeat(8_192)),
        format!(
            "export default {{ test: {{ retry: [{}] }} }};",
            "0,".repeat(8_192)
        ),
    ] {
        assert!(matches!(
            super::parse_bundled_config(Path::new("vitest.config.ts"), &source),
            Err(Refusal::SourceLimit)
        ));
    }
}

/// A JSX node creates implicit value uses only for the selected factory bindings in scope.
#[test]
fn jsx_imports_follow_the_selected_factory_and_scope() {
    let imports = "import { h, Fragment, Unused } from './helper'";
    for (header, body, mode, expected) in [
        ("", "<div />", "react", &["h"][..]),
        ("", "<></>", "react", &["h", "Fragment"][..]),
        ("", "const view = null", "react", &[][..]),
        ("", "<div />", "react-jsx", &[][..]),
        (
            "",
            "function View(h: unknown) { return <div /> }",
            "react",
            &[][..],
        ),
        (
            "",
            "function View() { type h = number; return <div /> }",
            "react",
            &[][..],
        ),
        ("/** @jsx Unused */", "<div />", "react", &["Unused"][..]),
        ("/**@jsx Unused*/", "<div />", "react", &["Unused"][..]),
        ("/** @jsxRuntime automatic */", "<div />", "react", &[][..]),
        (
            "/** @jsxRuntime classic @jsx h @jsxFrag Unused */",
            "<></>",
            "react-jsx",
            &["h", "Unused"][..],
        ),
        (
            "/** @jsx h */",
            "function View(h: unknown) { return <div /> }",
            "react",
            &["h"][..],
        ),
        ("/** @jsx h */", "const view = null", "react", &[][..]),
        ("", "/** @jsx Unused */\n<div />", "react", &["h"][..]),
    ] {
        let settings = super::EmitOptions {
            jsx: Some(mode.to_owned()),
            factory: Some("h".to_owned()),
            fragment: Some("Fragment".to_owned()),
            ..super::EmitOptions::default()
        };
        let parsed = super::parse_with_emit(
            Path::new("a.test.tsx"),
            &format!("{header}\n{imports}\n{body}"),
            &settings,
            false,
        )
        .unwrap();
        assert_eq!(parsed.parse_errors, 0);
        let names: Vec<_> = parsed
            .jsx_imports
            .into_iter()
            .flatten()
            .map(|symbol| parsed.scopes.symbol(symbol).name.as_str())
            .collect();
        assert_eq!(names, expected, "{header} {body} ({mode})");
    }
}

/// Metadata reads the direct annotation root in the decorated declaration's lexical scope.
#[test]
fn emitted_metadata_imports_use_decorated_direct_types() {
    let imports = "import { Marker, Other } from './helper'; const decorate = () => {};";
    for (body, keeps_marker) in [
        ("class Box { @decorate field!: Marker }", true),
        ("class Box { @decorate field!: (Marker) }", true),
        ("class Box { @decorate field!: Marker.Deep.Nested }", true),
        (
            "@decorate class Box { constructor(public marker: Marker) {} }",
            true,
        ),
        ("class Box { @decorate method(): Marker { throw 0 } }", true),
        (
            "class Box { method(@decorate value: Marker = null!) {} }",
            true,
        ),
        (
            "class Box { method(value: Marker): Marker; method(value: unknown) {} }",
            false,
        ),
        ("class Box { @decorate field!: Array<Marker> }", false),
        ("class Box { @decorate field!: typeof Marker }", false),
        ("class Box { @decorate field!: Marker | undefined }", false),
        ("class Box { @decorate field!: Marker & Other }", false),
        ("@decorate class Box {}; type Alias = Marker", false),
        (
            "type Alias = Marker; class Box { @decorate field!: Alias }",
            false,
        ),
    ] {
        let parsed = parsed(&format!("{imports} {body}"));
        assert_eq!(parsed.parse_errors, 0, "{body}");
        let symbols = parsed.decorator_metadata_imports();
        let marker = parsed.scopes.top_level("Marker").unwrap();
        assert_eq!(symbols.contains(&marker), keeps_marker, "{body}");
        assert_eq!(symbols.len(), usize::from(keeps_marker), "{body}");
    }
}

/// The first node of `kind`.
fn first(parsed: &Parsed, kind: &str) -> super::NodeId {
    parsed
        .tree
        .nodes()
        .find(|&node| parsed.tree.kind(node) == kind)
        .unwrap_or_else(|| panic!("no {kind}"))
}

/// Class keys execute in the enclosing frame; field values and ordinary methods bind their own.
#[test]
fn class_receiver_evaluation_frames() {
    for (body, expected) in [
        ("class C { [arguments[0]]() {} }", true),
        ("class C { [this.name]() {} }", true),
        ("class C extends arguments[0] {}", true),
        ("class C { field = this }", false),
        ("class C { static field = this }", false),
        ("class C { static { void this } }", false),
        ("class C { method() { return arguments[0] } }", false),
        ("class C { field = () => this }", false),
        ("class C { [(() => arguments[0])()]() {} }", true),
        (
            "class C { [(function () { return arguments[0] })()]() {} }",
            false,
        ),
        ("({ [arguments[0]]: 1 })", true),
        ("({ arguments: 1 })", false),
        ("value.arguments", false),
        ("({ arguments })", true),
        ("arguments: while (false) { break arguments }", false),
        ("const arguments = 1", false),
    ] {
        let source = format!("function callback() {{ {body} }}");
        let parsed = parsed(&source);
        let function = first(&parsed, "FunctionDeclaration");
        let body = parsed.tree.child(function, "body").unwrap();
        assert_eq!(
            super::uses_receiver(&parsed.tree, &parsed.scopes, body),
            expected,
            "{source}"
        );
    }
}

/// Serializing the parser's number to JSON and back must preserve its exact IEEE value.
#[test]
fn numeric_literals_preserve_their_ieee_value() {
    for spelling in [
        "201562347225087.63",
        "201562347225087.62",
        "9007199254740993",
        "1.0000000000000002",
        "2.2250738585072014e-308",
        "1.7976931348623157e308",
    ] {
        let parsed = parsed(&format!("const input = {spelling};"));
        let literals: Vec<_> = parsed
            .tree
            .nodes()
            .filter(|&node| parsed.tree.kind(node) == "Literal")
            .collect();
        assert_eq!(literals.len(), 1, "{spelling}");
        let super::Field::Value(serde_json::Value::Number(value)) =
            parsed.tree.field_of(literals[0], "value")
        else {
            panic!("not a number: {spelling}")
        };
        assert_eq!(
            value.as_f64().unwrap().to_bits(),
            spelling.parse::<f64>().unwrap().to_bits(),
            "{spelling}"
        );
    }
}

#[test]
fn the_tree_is_the_estree_serialization_with_parents() {
    let parsed = parsed("describe('é', () => { it('a', () => {}) })");
    let tree = &parsed.tree;
    assert_eq!(tree.kind(tree.root()), "Program");
    let calls: Vec<_> = tree
        .nodes()
        .filter(|&node| tree.kind(node) == "CallExpression")
        .collect();
    assert_eq!(calls.len(), 2);
    let inner = calls[1];
    assert!(tree.ancestors(inner).any(|ancestor| ancestor == calls[0]));
    // Byte offsets, as oxc's spans are: `é` is two bytes.
    let title = tree.list(calls[0], "arguments")[0].unwrap();
    assert_eq!(tree.span(title), super::Span { start: 9, end: 13 });
    assert_eq!(tree.text(title, "value"), Some("é"));
    let callee = tree.child(inner, "callee").unwrap();
    assert_eq!(tree.text(callee, "name"), Some("it"));
    // The arrow body's statement shares the call's span and holds it.
    let statement = tree.outermost(tree.span(inner)).unwrap();
    assert_eq!(tree.kind(statement), "ExpressionStatement");
    assert_eq!(
        tree.find(tree.span(inner), &["CallExpression"]),
        Some(inner)
    );
    assert!(tree.list(inner, "missing").is_empty());
    assert!(!tree.flag(inner, "optional"));
}

/// Only a local export with nothing in it is an empty export.
#[test]
fn an_empty_local_export_declares_and_loads_nothing() {
    for (source, empty) in [
        ("export {}", true),
        ("export type {}", true),
        ("export {} from './other'", false),
        ("export const value = 1", false),
        ("export { value }", false),
        (";", false),
    ] {
        let parsed = parsed(source);
        let statement = parsed.tree.list(parsed.tree.root(), "body")[0].unwrap();
        assert_eq!(parsed.tree.empty_export(statement), empty, "{source}");
    }
}

/// A node's descendants are every node inside its span, and nothing after it.
#[test]
fn descendants_are_the_nodes_inside_a_span() {
    let parsed = parsed("f(() => { a; b }); c");
    let tree = &parsed.tree;
    let arrow = first(&parsed, "ArrowFunctionExpression");
    let span = tree.span(arrow);
    let inside: Vec<_> = tree
        .nodes()
        .filter(|&node| node != arrow && span.contains(tree.span(node)))
        .collect();
    assert_eq!(tree.descendants(arrow).collect::<Vec<_>>(), inside);
    assert!(
        inside.len() >= 5,
        "the body, two statements and their identifiers"
    );
    assert_eq!(
        tree.descendants(tree.root()).count(),
        tree.nodes().count() - 1
    );
}

#[test]
fn wrappers_unwrap_to_the_expression_they_hold() {
    let parsed = parsed("const x = ((y as any)!) satisfies unknown");
    let tree = &parsed.tree;
    let declarator = first(&parsed, "VariableDeclarator");
    let init = tree.child(declarator, "init").unwrap();
    let inner = tree.inner(init);
    assert_eq!(tree.kind(inner), "Identifier");
    assert_eq!(tree.outer_parent(inner), Some(declarator));
}

#[test]
fn positions_are_one_based_lines_and_utf16_columns() {
    let source = "a\n😀b\nc";
    let lines = Lines::new(source);
    let b = source.find('b').unwrap() as u32;
    // `😀` is four UTF-8 bytes and two UTF-16 units.
    assert_eq!(lines.position(source, b), (2, 3));
    assert_eq!(lines.position(source, 0), (1, 1));
    assert_eq!(lines.line(source.len() as u32), 3);
    assert_eq!(lines.line(2), 2);
}

#[test]
fn scopes_classify_declarations_and_references() {
    let parsed = parsed(
        "import { it as test } from 'vitest'\n\
         import all, * as ns from './x'\n\
         let n = 0\n\
         function f() { n++ }\n\
         class C {}\n\
         test('a', (p) => { f(n, p, all, ns, C, undeclared) })",
    );
    let scopes = &parsed.scopes;
    let tree = &parsed.tree;
    let by_name = |name: &str| {
        scopes
            .symbols()
            .find(|&symbol| scopes.symbol(symbol).name == name)
            .unwrap_or_else(|| panic!("no symbol {name}"))
    };
    let test = by_name("test");
    match &scopes.symbol(test).declaration {
        Declaration::Import {
            import,
            specifier,
            imported,
        } => {
            assert_eq!(imported, &Imported::Named("it".to_owned()));
            assert_eq!(tree.kind(*import), "ImportDeclaration");
            assert_eq!(tree.kind(*specifier), "ImportSpecifier");
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        scopes.symbol(by_name("all")).declaration,
        Declaration::Import {
            imported: Imported::Default,
            ..
        }
    ));
    assert!(matches!(
        scopes.symbol(by_name("ns")).declaration,
        Declaration::Import {
            imported: Imported::Namespace,
            ..
        }
    ));
    let n = by_name("n");
    let Declaration::Variable(declarator) = scopes.symbol(n).declaration else {
        panic!("n is a variable");
    };
    assert_eq!(tree.kind(declarator), "VariableDeclarator");
    let writes: Vec<bool> = scopes
        .symbol(n)
        .references
        .iter()
        .map(|r| r.write)
        .collect();
    assert_eq!(writes, [true, false]);
    assert!(scopes.symbol(n).references.iter().all(|r| r.node.is_some()));
    assert!(matches!(
        scopes.symbol(by_name("f")).declaration,
        Declaration::Function(_)
    ));
    assert!(matches!(
        scopes.symbol(by_name("C")).declaration,
        Declaration::Class(_)
    ));
    let p = by_name("p");
    assert!(matches!(
        scopes.symbol(p).declaration,
        Declaration::Other(Some(_))
    ));
    assert!(!scopes.symbol(p).top_level);
    assert!(scopes.symbol(n).top_level);
    assert_eq!(scopes.top_level("n"), Some(n));
    assert_eq!(scopes.top_level("p"), None);
    assert_eq!(scopes.declaration_node(n), Some(declarator));
    let undeclared = parsed.tree.nodes().find(|&node| {
        tree.kind(node) == "Identifier" && tree.text(node, "name") == Some("undeclared")
    });
    let at = tree.span(undeclared.unwrap()).start;
    assert_eq!(scopes.name_at(at), Some(Name::Reference(None)));
    assert!(scopes.is_global_at(at));
    assert_eq!(scopes.symbol_at(scopes.symbol(n).span.start), Some(n));
}

#[test]
fn a_string_import_name_is_read_as_text() {
    let parsed = parsed("import { 'a-b' as x } from './m'\nx");
    let x = parsed.scopes.top_level("x").unwrap();
    assert!(matches!(
        &parsed.scopes.symbol(x).declaration,
        Declaration::Import { imported: Imported::Named(name), .. } if name == "a-b"
    ));
}

#[test]
fn refusals_name_their_cause() {
    assert_eq!(
        parse(Path::new("a.txt"), "x").err(),
        Some(Refusal::UnsupportedSource)
    );
    assert_eq!(parse(Path::new("a.ts"), "(((").err(), Some(Refusal::Fatal));
    let nested = |depth: usize| format!("x = {}1{}", "[".repeat(depth), "]".repeat(depth));
    assert_eq!(
        parse(Path::new("a.ts"), &nested(300)).err(),
        Some(Refusal::SourceLimit)
    );
    // Deeper than serde's own limit, within the preflight's.
    assert!(parse(Path::new("a.ts"), &nested(250)).is_ok());
    let recovered =
        parse(Path::new("a.ts"), "x = a ?? b || c; it('a', () => {})").expect("recovers");
    assert!(recovered.parse_errors > 0);
}

/// A source the preflight admits is parsed, however deep, without exhausting the caller's stack.
#[test]
fn an_admitted_source_parses_on_a_stack_of_its_own() {
    let source = format!("let a; {}0;", "a=".repeat(5_000));
    // A test thread's stack is a few megabytes, far less than the parse needs.
    let parsed = std::thread::Builder::new()
        .stack_size(1 << 20)
        .spawn(move || parse(Path::new("a.ts"), &source).map(|parsed| parsed.tree.nodes().count()))
        .unwrap()
        .join()
        .unwrap();
    assert!(parsed.is_ok_and(|nodes| nodes > 10_000));
}

#[test]
fn a_lone_surrogate_is_spelled_as_the_string_reader_spells_it() {
    let parsed = parsed("it('\\ud800x\\ud83d\\ude00', () => {})");
    let literal = parsed
        .tree
        .nodes()
        .find(|&node| parsed.tree.kind(node) == "Literal")
        .unwrap();
    assert_eq!(parsed.tree.text(literal, "value"), Some("\u{FFFD}d800x😀"));
    assert_eq!(
        spell_lone_surrogates(r#"{"a":"\\ud800"}"#),
        r#"{"a":"\\ud800"}"#
    );
    assert_eq!(
        spell_lone_surrogates(r#""\uDC00\n""#),
        "\"\u{FFFD}dc00\\n\""
    );
    assert_eq!(spell_lone_surrogates(r#""A""#), r#""A""#);
}

/// Module resolution decodes real Unicode filenames but never aliases a lone surrogate to one.
#[test]
fn nc65_resolution_does_not_map_surrogates_to_real_replacement_paths() {
    let (_directory, root) = project(&[
        ("main.test.ts", ""),
        ("�d800.ts", "export const x = 1"),
        ("�fffd.ts", "export const x = 2"),
    ]);
    let from = root.join("main.test.ts");
    let sources = super::Sources::default();
    let invalid = super::text::from_utf16("./".encode_utf16().chain([0xd800]));
    assert!(sources.resolve(&from, &invalid, &root).is_none());
    for path in ["./�d800", "./�fffd"] {
        assert_eq!(
            sources
                .resolve(&from, &super::text::from_utf8(path), &root)
                .map(|file| file.canonicalize().unwrap()),
            Some(
                root.join(format!("{}.ts", &path[2..]))
                    .canonicalize()
                    .unwrap()
            )
        );
        assert_eq!(
            resolve(&from, path, &root),
            sources.resolve(&from, &super::text::from_utf8(path), &root)
        );
    }
}

/// A project directory with `files`, returned with its root.
fn project(files: &[(&str, &str)]) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    for (path, content) in files {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }
    let root = dir.path().to_path_buf();
    (dir, root)
}

#[test]
fn resolution_names_project_sources_only() {
    let (_dir, root) = project(&[
        ("src/a.test.ts", ""),
        ("src/helper.ts", ""),
        ("src/lib/index.ts", ""),
        ("src/alias/target.ts", ""),
        ("src/data.json", "{}"),
        (
            "tsconfig.json",
            r#"{"compilerOptions":{"baseUrl":".","paths":{"@/*":["src/alias/*"]}}}"#,
        ),
        (
            "node_modules/pkg/package.json",
            r#"{"name":"pkg","main":"index.js"}"#,
        ),
        ("node_modules/pkg/index.js", ""),
    ]);
    let from = root.join("src/a.test.ts");
    let name = |specifier: &str| {
        resolve(&from, specifier, &root).map(|file| {
            file.strip_prefix(fs::canonicalize(&root).unwrap())
                .or_else(|_| file.strip_prefix(&root))
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/")
        })
    };
    assert_eq!(name("./helper").as_deref(), Some("src/helper.ts"));
    assert_eq!(name("./lib").as_deref(), Some("src/lib/index.ts"));
    assert_eq!(name("@/target").as_deref(), Some("src/alias/target.ts"));
    assert_eq!(name("./data.json"), None);
    assert!(
        resolve_file(&from, "./data.json", &root).is_some_and(|file| file.ends_with("data.json"))
    );
    assert_eq!(resolve_file(&from, "pkg", &root), None);
    assert_eq!(name("pkg"), None);
    assert_eq!(name("./missing"), None);
    let inner = root.join("src");
    assert_eq!(resolve(&from, "../tsconfig.json", &inner), None);
    assert_eq!(resolve(&from, "./helper", &root.join("src/lib")), None);
}

/// The `oxc_*` crates `source` names in code (not in `//` comments).
fn oxc_paths(source: &str) -> Vec<String> {
    let mut found = Vec::new();
    for line in source.lines() {
        let code = line.split("//").next().unwrap_or_default();
        let mut rest = code;
        while let Some(at) = rest.find("oxc_") {
            let before = rest[..at].chars().next_back();
            let name: String = rest[at..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            let after = &rest[at + name.len()..];
            if !before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '`')
                && after.starts_with("::")
            {
                found.push(name.clone());
            }
            rest = &rest[at + name.len()..];
        }
    }
    found
}

/// Every `.rs` file under `dir`.
fn rust_files(dir: &Path, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, files);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
}

#[test]
fn only_the_parser_layer_imports_oxc() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    assert!(
        files.len() >= 100,
        "only {} source files were scanned",
        files.len()
    );
    let allowed = |path: &Path| {
        let relative = path.strip_prefix(&src).unwrap();
        let first = relative.components().next().unwrap().as_os_str();
        ["lang", "lang.rs"].iter().any(|allowed| first == *allowed)
    };
    let mut importing = 0;
    for file in files {
        let found = oxc_paths(&fs::read_to_string(&file).unwrap());
        if allowed(&file) {
            importing += usize::from(!found.is_empty());
            continue;
        }
        assert!(
            found.is_empty(),
            "{} names {found:?}; parse through `crate::lang`",
            file.display()
        );
    }
    assert!(
        importing >= 2,
        "the parser layers import oxc in only {importing} files"
    );
}

#[test]
fn the_containment_check_sees_code_and_ignores_prose() {
    assert_eq!(
        oxc_paths("use oxc_ast::ast::Expression; // oxc_span::Span in a comment"),
        ["oxc_ast"]
    );
    assert_eq!(
        oxc_paths("let x = oxc_span::Span::default();"),
        ["oxc_span"]
    );
    assert!(oxc_paths("//! the `oxc_resolver`-based resolver").is_empty());
    assert!(oxc_paths("my_oxc_ast::thing()").is_empty());
}

#[test]
fn patterns_bind_every_name_they_spell() {
    let parsed = parsed("const [a, , ...rest] = x\nconst { b = 1, 'c': d, ...others } = y");
    let tree = &parsed.tree;
    let names: Vec<String> = tree
        .nodes()
        .filter(|&node| tree.kind(node) == "VariableDeclarator")
        .flat_map(|declarator| {
            super::bound_symbols(tree, &parsed.scopes, tree.child(declarator, "id").unwrap())
        })
        .map(|symbol| parsed.scopes.symbol(symbol).name.clone())
        .collect();
    assert_eq!(names, ["a", "rest", "b", "d", "others"]);
    let keys: Vec<Option<&str>> = tree
        .nodes()
        .filter(|&node| tree.kind(node) == "Property")
        .map(|property| super::property_name(tree, property))
        .collect();
    assert_eq!(keys, [Some("b"), Some("c")]);
    let computed = parsed_property("const o = { [k]: 1 }");
    assert_eq!(computed, None);
}

/// The static name of the first property `source` spells.
fn parsed_property(source: &str) -> Option<String> {
    let parsed = parsed(source);
    let tree = &parsed.tree;
    let property = tree.nodes().find(|&node| tree.kind(node) == "Property")?;
    super::property_name(tree, property).map(str::to_owned)
}

/// A refused manifest is charged to the thread whose lookup needed it, however many threads
/// resolve at once: a healthy import never reads as refused, and a refused one always does.
#[test]
fn concurrent_lookups_keep_their_own_manifest_refusals() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    for (name, manifest) in [
        ("healthy", r#"{"name":"healthy"}"#.to_owned()),
        (
            "refused",
            format!(r#"{{"name":"refused"}}{}"#, " ".repeat(1024 * 1024)),
        ),
    ] {
        let package = root.join("node_modules").join(name);
        fs::create_dir_all(&package).unwrap();
        fs::write(package.join("index.js"), "export const value = 1;").unwrap();
        fs::write(package.join("package.json"), manifest).unwrap();
    }
    let importer = root.join("a.test.ts");
    fs::write(&importer, "").unwrap();
    std::thread::scope(|scope| {
        for thread in 0..8 {
            let (importer, root) = (&importer, &root);
            scope.spawn(move || {
                let package = if thread % 2 == 0 {
                    "healthy"
                } else {
                    "refused"
                };
                for _ in 0..50 {
                    let _ = resolve_file(importer, package, root);
                    assert_eq!(
                        super::take_manifest_refusal(),
                        package == "refused",
                        "{package}"
                    );
                }
            });
        }
    });
}
/// Proof-cache storage includes owned strings and nodes and reserves receiver-cache growth.
#[test]
fn proof_storage_accounts_for_owned_data_before_receiver_memoization() {
    let short = parse(Path::new("helper.ts"), "import {named as alias} from './other';const x=['a',/a/g,`x${alias}`];export function run(){return this.x}").unwrap();
    let source = format!("import {{named as alias}} from './other';const x=['{}',/a/g,`x${{alias}}`];export function run(){{return this.x}}", "0".repeat(8192));
    let long = parse(Path::new("helper.ts"), &source).unwrap();
    assert!(long.proof_bytes() >= short.proof_bytes() + 8191);
    let before = long.proof_bytes();
    for node in long.tree.nodes() {
        super::uses_receiver(&long.tree, &long.scopes, node);
    }
    assert_eq!(long.proof_bytes(), before);
}

/// Reads of `Reference::write` in `source`'s code: `.write` not called, outside `//` comments.
fn write_reads(source: &str) -> usize {
    source
        .lines()
        .map(|line| {
            let code = line.split("//").next().unwrap_or_default();
            code.match_indices(".write")
                .filter(|&(at, _)| {
                    let rest = &code[at + ".write".len()..];
                    !rest.starts_with(|c: char| c.is_alphanumeric() || c == '_')
                        && !rest.trim_start().starts_with('(')
                })
                .count()
        })
        .sum()
}

/// Whether a binding is ever written is proved once, in `lang::proof`. The files below still read
/// `Reference::write` for other questions (a write inside a span, while registering, outside an
/// update); each count may fall, and a new reader routes through the proof module instead.
#[test]
fn binding_writes_are_read_through_the_proof_module() {
    const READERS: [(&str, usize); 11] = [
        ("behavior/dataflow.rs", 1),
        ("corpus/runners/batch/closure.rs", 1),
        ("corpus/runners/factory_result.rs", 1),
        ("lang/proof.rs", 1),
        ("normal.rs", 5),
        ("normal/form.rs", 1),
        ("normal/hooks.rs", 1),
        ("normal/identity.rs", 1),
        ("normal/population.rs", 1),
        ("normal/row_values.rs", 1),
        ("normal/titles.rs", 2),
    ];
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    assert!(
        files.len() >= 100,
        "only {} files were scanned",
        files.len()
    );
    let mut total = 0;
    for file in files {
        let relative = file.strip_prefix(&src).unwrap();
        let name = relative.file_name().unwrap().to_string_lossy();
        if name == "tests.rs"
            || name.ends_with("_tests.rs")
            || relative
                .components()
                .any(|part| part.as_os_str() == "tests")
        {
            continue;
        }
        let key = relative.to_string_lossy().replace('\\', "/");
        let found = write_reads(&fs::read_to_string(&file).unwrap());
        let allowed = READERS
            .iter()
            .find(|(path, _)| *path == key)
            .map_or(0, |&(_, count)| count);
        assert!(
            found <= allowed,
            "{key} reads `Reference::write` {found} times, {allowed} allowed: prove the binding \
             with `lang::proof` (or lower this table when a reader goes)"
        );
        total += found;
    }
    let allowed: usize = READERS.iter().map(|(_, count)| count).sum();
    assert_eq!(
        total, allowed,
        "a reader went: lower its count in this table"
    );
}

#[test]
fn the_write_ratchet_sees_reads_and_ignores_calls_and_prose() {
    assert_eq!(write_reads("if reference.write {"), 1);
    assert_eq!(write_reads("    .any(|r| r.write)"), 1);
    assert_eq!(write_reads("                reference.write"), 1);
    assert_eq!(write_reads("file.write(bytes); out.write_all(b)"), 0);
    assert_eq!(write_reads("x.write (bytes)"), 0);
    assert_eq!(write_reads("// a reference.write in prose"), 0);
    assert_eq!(write_reads("let w = reference.writes;"), 0);
}
