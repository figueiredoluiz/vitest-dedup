//! Completion, uncertainty and bounded-work contracts over permanent owned inputs.

use super::*;
use std::path::Path;

/// Parse a source without letting recovered syntax satisfy a proof assertion.
fn parse_clean(path: &str, source: &str) -> Parsed {
    let parsed = super::super::parse(Path::new(path), source)
        .unwrap_or_else(|error| panic!("{error:?}: {source}"));
    assert_eq!(parsed.parse_errors, 0, "{source}");
    parsed
}

/// Missing syntax evidence preserves construction without establishing completed evaluation.
fn assert_unproved_construction(parsed: &Parsed) {
    assert!(!parsed.module_syntax_proved);
    let value = initializer(parsed, "value");
    let mut proof = OperandProof::new(parsed, usize::MAX);
    assert!(proof.construction(value, &mut 4096));
    assert_eq!(proof.value(value, &mut 4096), OperandCompletion::Inert);
    assert_eq!(
        proof.primitive_data(value, &mut 4096),
        OperandCompletion::Unknown
    );
}

/// Data kinds reuse binding/read proofs and never admit executable or aliased composites.
#[test]
fn primitive_data_uses_existing_source_facts() {
    for (source, supported) in [
        ("const value = [1, 'x', true, null, [2]];", true),
        ("const value = ([1] as const)!;", true),
        (
            "const scalar=1; const alias=scalar; const value=[alias,scalar];",
            true,
        ),
        ("export const scalar=1; const value=[scalar];", true),
        (
            "type T=number; const scalar=1 as T; const value=[scalar];",
            true,
        ),
        (
            "const scalar=[]; { const scalar=1; const value=[scalar]; }",
            true,
        ),
        ("const value = [1,,2];", false),
        ("const value = [...[1]];", false),
        ("const value = [{x:1}];", false),
        ("const value = [() => 1];", false),
        ("const value = [1n];", false),
        ("const value = [-1];", false),
        ("const value = [`text`];", false),
        ("const value = [undefined];", false),
        ("const value = [read()];", false),
        ("const scalar=[1]; const value=[scalar];", false),
        ("const scalar={x:1}; const value=[scalar];", false),
        ("const scalar=()=>1; const value=[scalar];", false),
        ("let scalar=1; const value=[scalar];", false),
        ("const value=[scalar]; const scalar=1;", false),
        ("const {scalar}=1; const value=[scalar];", false),
        ("declare const scalar: number; const value=[scalar];", false),
        (
            "import type {scalar} from './source'; const value=[scalar];",
            false,
        ),
        (
            "const scalar=1; { const scalar=[]; const value=[scalar]; }",
            false,
        ),
        (
            "const scalar=1; function write(){scalar=2} const value=[scalar];",
            false,
        ),
        (
            "const scalar=1; function dynamic(){eval('')} const value=[scalar];",
            false,
        ),
    ] {
        let parsed = parse_clean("proof.ts", source);
        assert!(parsed.module_syntax_proved, "{source}");
        let mut proof = OperandProof::new(&parsed, 65_536);
        assert_eq!(
            proof.primitive_data(initializer(&parsed, "value"), &mut 4096),
            if supported {
                OperandCompletion::Proved
            } else {
                OperandCompletion::Unknown
            },
            "{source}"
        );
    }
}

/// Slots and wrapper/node visits are charged on cold and repeated data proofs before allocation.
#[test]
fn primitive_data_bounds_each_traversal() {
    let count = 512;
    let source = format!("const value=[{}];", vec!["0"; count].join(","));
    let parsed = parse_clean("proof.ts", &source);
    assert!(parsed.module_syntax_proved);
    let value = initializer(&parsed, "value");
    let leaf = parsed
        .tree
        .list_entries(value, "elements")
        .next()
        .unwrap()
        .unwrap();
    let work = 3 * count + 3;
    let mut proof = OperandProof::new(&parsed, work * 2);
    for remaining in [work, 0] {
        assert_eq!(
            proof.primitive_data(value, &mut (count + 1)),
            OperandCompletion::Proved
        );
        assert_eq!(proof.remaining(), remaining);
    }
    let mut local = OperandProof::new(&parsed, work);
    let mut visits = count;
    assert_eq!(
        local.primitive_data(value, &mut visits),
        OperandCompletion::Limit
    );
    assert_eq!(local.remaining(), work - 3);
    assert!(!local.limited());
    assert_eq!(
        local.primitive_data(leaf, &mut 1),
        OperandCompletion::Proved
    );
    let mut global = OperandProof::new(&parsed, work - 1);
    assert_eq!(
        global.primitive_data(value, &mut (count + 1)),
        OperandCompletion::Limit
    );
    assert!(global.limited());
    assert_eq!(
        global.primitive_data(leaf, &mut 1),
        OperandCompletion::Limit
    );
}

/// Repeated text is bounded even through cached scalar aliases and transparent wrappers.
#[test]
fn table_data_text_bound_counts_repeated_leaves() {
    let text = "é".repeat(16);
    for cell in [format!("'{text}'"), "scalar".into(), "alias".into()] {
        for count in [128, 129] {
            let source = format!(
                "const scalar='{text}'; const alias=scalar; const value=([[{}]] as const)!;",
                vec![cell.as_str(); count].join(",")
            );
            let parsed = parse_clean("proof.ts", &source);
            assert!(parsed.module_syntax_proved);
            let mut proof = OperandProof::new(&parsed, 65_536);
            for _ in 0..2 {
                assert_eq!(
                    proof.primitive_data(initializer(&parsed, "value"), &mut 4096),
                    if count == 128 {
                        OperandCompletion::Proved
                    } else {
                        OperandCompletion::Limit
                    },
                    "{cell}/{count}"
                );
                assert!(!proof.limited());
            }
            assert_eq!(
                proof.primitive_data(initializer(&parsed, "scalar"), &mut 4096),
                OperandCompletion::Proved
            );
        }
    }
}

/// An early hole charges inspected slots only, even on a repeated structural proof.
#[test]
fn sparse_data_slots_stop_at_first_hole() {
    for width in [8, 512] {
        for prefix in [0, 1, 3] {
            let mut cells = vec![""; width];
            cells[..prefix].fill("1");
            let source = format!("const value=[{},];", cells.join(","));
            let parsed = parse_clean("proof.ts", &source);
            assert!(parsed.module_syntax_proved);
            let mut proof = OperandProof::new(&parsed, 65_536);
            for _ in 0..2 {
                let before = proof.remaining();
                assert_eq!(
                    proof.primitive_data(initializer(&parsed, "value"), &mut 4096),
                    OperandCompletion::Unknown
                );
                assert_eq!(before - proof.remaining(), prefix + 4, "{width}/{prefix}");
                assert!(!proof.limited());
            }
        }
    }
}

/// Locate the initializer of one uniquely named proof binding.
fn initializer(parsed: &Parsed, name: &str) -> NodeId {
    let symbol = parsed
        .scopes
        .symbols()
        .find(|&symbol| parsed.scopes.symbol(symbol).name == name)
        .unwrap();
    let Declaration::Variable(declaration) = parsed.scopes.symbol(symbol).declaration else {
        panic!("expected a variable")
    };
    parsed.tree.child(declaration, "init").unwrap()
}

/// One owned straight-line test site's call identity.
fn registration_call(parsed: &Parsed) -> NodeId {
    parsed
        .tree
        .nodes()
        .find(|&node| {
            parsed.tree.kind(node) == "CallExpression"
                && parsed
                    .tree
                    .child(node, "callee")
                    .is_some_and(|callee| parsed.tree.text(callee, "name") == Some("register"))
        })
        .unwrap()
}

/// Predecessor facts compose existing initialization proofs without predicting call effects.
#[test]
fn predecessor_completion_is_strict_and_bounded() {
    for (prefix, complete) in [
        ("import { test } from 'vitest';", true),
        ("const value=[1,2];value;", true),
        ("let value=0;", true),
        ("var value;", true),
        ("function deferred(){throw 1;}", true),
        ("for(const item of [1]){break;}", true),
        ("for(const item of [1]){continue;}", true),
        ("outer:{for(const item of [1]){break outer;}}", true),
        ("switch(1){case 1:break;}", true),
        ("interface Item{};declare const value:number;", true),
        ("read();", false),
        ("const value=read();", false),
        ("const value=later;const later=1;", false),
        ("const {value}={value:1};", false),
        ("if(false){throw 1;}", false),
        ("test('earlier',()=>{});", false),
    ] {
        for block in [false, true] {
            let source = if block {
                format!("{{{prefix}register();}}")
            } else {
                format!("{prefix}register();")
            };
            if block && prefix.starts_with("import") {
                continue;
            }
            let parsed = parse_clean("prefix.ts", &source);
            let site = registration_call(&parsed);
            let mut proof = OperandProof::new(&parsed, 65_536);
            assert_eq!(
                proof.predecessors_complete(site, parsed.tree.root()),
                complete,
                "{source}"
            );
            assert!(!OperandProof::new(&parsed, 0).predecessors_complete(site, parsed.tree.root()));
            let source = if block {
                format!("{{register();{prefix}}}")
            } else {
                format!("register();{prefix}")
            };
            let parsed = parse_clean("suffix.ts", &source);
            let site = registration_call(&parsed);
            assert_eq!(
                OperandProof::new(&parsed, 65_536).successors_complete(site, parsed.tree.root()),
                complete,
                "{source}"
            );
            assert!(!OperandProof::new(&parsed, 0).successors_complete(site, parsed.tree.root()));
        }
    }
    let parsed = parse_clean("embedded.ts", "outer(register())");
    let site = registration_call(&parsed);
    assert!(!OperandProof::new(&parsed, 65_536).predecessors_complete(site, parsed.tree.root()));
    assert!(!OperandProof::new(&parsed, 65_536).successors_complete(site, parsed.tree.root()));
    for source in [
        "for(register();read();){ }",
        "for(let value=register();false;){ }",
        "for(const value of register()){ }",
        "if(register()){read();}",
        "switch(register()){default:read();}",
        "const value=register(),later=read();",
        "[register(),read()];",
        "register()+read();",
    ] {
        let parsed = parse_clean("embedded.ts", source);
        let site = registration_call(&parsed);
        assert!(
            !OperandProof::new(&parsed, 65_536).predecessors_complete(site, parsed.tree.root()),
            "{source}"
        );
        assert!(
            !OperandProof::new(&parsed, 65_536).successors_complete(site, parsed.tree.root()),
            "{source}"
        );
    }
}

/// Relative statement proofs visit nested erased wrappers in linear source work.
#[test]
fn relative_statement_wrappers_have_linear_work() {
    let owned =
        include_str!("../../../fixtures/oracle/table-cutoff-registration/wrapper-work.test.ts");
    for suffix in ["!", " as unknown", " satisfies unknown"] {
        for depth in [1, 8, 32, 64, 128] {
            let source = owned.replace(
                "register.each([1, 2])('wrapped %i', value => expect(value).toBe(value))!",
                &format!(
                    "register.each([1, 2])('wrapped %i', value => expect(value).toBe(value)){}",
                    suffix.repeat(depth)
                ),
            );
            let parsed = parse_clean("wrapper-work.test.ts", &source);
            let tree = &parsed.tree;
            let site = tree
                .nodes()
                .find(|&node| {
                    tree.kind(node) == "CallExpression"
                        && tree
                            .list(node, "arguments")
                            .first()
                            .and_then(|argument| *argument)
                            .is_some_and(|argument| {
                                tree.text(argument, "value") == Some("wrapped %i")
                            })
                })
                .unwrap();
            let statement = tree
                .ancestors(site)
                .find(|&node| tree.kind(node) == "ExpressionStatement")
                .unwrap();
            for before in [true, false] {
                let start = tree.wrapper_steps.get();
                let mut proof = OperandProof::new(&parsed, 65_536);
                assert!(proof.relative_statements_complete(site, statement, before));
                let visits = tree.wrapper_steps.get() - start;
                assert!(visits <= depth * 2 + 4, "{suffix}/{depth}: {visits}");
                assert!(!OperandProof::new(&parsed, 0)
                    .relative_statements_complete(site, statement, before));
            }
        }
    }
}

/// The exact runtime source separates initialized construction from two throwing reads.
#[test]
fn operand_completion_requires_initialization() {
    let source = include_str!("../../../fixtures/oracle/operand-completion/proof.ts");
    let parsed = parse_clean("proof.ts", source);
    let mut proof = OperandProof::new(&parsed, usize::MAX);
    for (name, expected) in [
        ("literal", OperandCompletion::Proved),
        ("initialized", OperandCompletion::Proved),
        ("callable", OperandCompletion::Proved),
        ("fromImport", OperandCompletion::Inert),
        ("earlyRead", OperandCompletion::Inert),
        ("branchRead", OperandCompletion::Inert),
    ] {
        assert_eq!(
            proof.value(initializer(&parsed, name), &mut 4096),
            expected,
            "{name}"
        );
    }
}

/// An initialized ambient literal is erased and can read a global getter instead.
#[test]
fn operand_completion_refuses_erased_initializers() {
    let source = include_str!("../../../fixtures/recall/inert-flow-ambient-constant/run.test.ts");
    let parsed = parse_clean("run.test.ts", source);
    let read = parsed
        .tree
        .nodes()
        .find(|&node| parsed.tree.kind(node) == "IfStatement")
        .and_then(|node| parsed.tree.child(node, "test"))
        .unwrap();
    let mut proof = OperandProof::new(&parsed, usize::MAX);
    assert!(proof.construction(read, &mut 4096));
    assert_eq!(proof.value(read, &mut 4096), OperandCompletion::Inert);
    for source in [
        "declare const source=1;const value=source",
        "export declare const source=1;const value=source",
        "declare namespace N {const source=1;const value=source}",
    ] {
        let parsed = parse_clean("proof.ts", source);
        assert_ne!(
            OperandProof::new(&parsed, usize::MAX).value(initializer(&parsed, "value"), &mut 4096),
            OperandCompletion::Proved,
            "{source}"
        );
    }
}

/// The parser's unchecked regular expressions cannot establish successful evaluation.
#[test]
fn operand_completion_keeps_unchecked_regexes_uncertain() {
    let unchecked = include_str!("../../../fixtures/oracle/operand-completion/unchecked-regex.js");
    for source in [unchecked, "const value=/valid/", "const value=/valid/u"] {
        assert_unproved_construction(&parse_clean("proof.js", source));
    }
}

/// Shallow source width does not replace the operand's own completion proof.
#[test]
fn operand_completion_supports_bounded_shallow_modules() {
    for count in [512, 1024] {
        for (path, tail) in [
            ("proof.js", "const value=1"),
            (
                "proof.ts",
                "interface Item{};declare const erased:number;const value=1",
            ),
        ] {
            let source = format!("import {{}} from 'vitest';{}{tail}", "0;".repeat(count));
            let parsed = parse_clean(path, &source);
            assert!(parsed.module_syntax_proved);
            assert_eq!(
                OperandProof::new(&parsed, usize::MAX)
                    .value(initializer(&parsed, "value"), &mut 4096),
                OperandCompletion::Proved
            );
        }
    }
}

/// Unchecked syntax elsewhere can reject the source before a supported operand is evaluated.
#[test]
fn operand_completion_requires_recorded_source_syntax() {
    for source in [
        "const value=()=>/(/",
        "const value=function(){return /(/;}",
        "function source(){return /(/;}const value=source",
        "const unused=/(/;const value=1",
    ] {
        assert_unproved_construction(&parse_clean("proof.js", source));
    }
    for (path, source) in [
        ("proof.cts", "const value=1".to_owned()),
        (
            "proof.js",
            format!(
                "import {{}} from 'vitest';{}const value=1",
                "0;".repeat(4096)
            ),
        ),
    ] {
        assert_unproved_construction(&parse_clean(path, &source));
    }
}

/// Name-comparison diagnostics must fit a separate bound even in shallow modules.
#[test]
fn larger_module_syntax_bounds_identifier_work() {
    for width in [4, 128, 1024] {
        let name = "n".repeat(width);
        for (tail, typescript_proved) in [
            (
                format!("const {name}=1;export {{{name}}};const value=1"),
                false,
            ),
            (
                format!("class Box{{#{name}=1;read(){{return this.#{name}}}}};const value=1"),
                true,
            ),
        ] {
            for extension in ["js", "ts"] {
                let source = shallow_strict_source(&tail);
                let parsed = parse_clean(&format!("proof.{extension}"), &source);
                assert_eq!(
                    parsed.module_syntax_proved,
                    width < 1024 && (extension == "js" || typescript_proved)
                );
            }
        }
    }
}

/// Unsupported JSDoc type modifiers must not allocate repeated early-error help text.
#[test]
fn larger_module_syntax_skips_jsdoc_diagnostics() {
    for annotation in ["?string", "string?", "!string", "string!", "(?)"] {
        let source = shallow_strict_source(&format!("type Item={annotation};const value=1"));
        let parsed = parse_clean("proof.ts", &source);
        assert!(!parsed.module_syntax_proved);
        assert!(!parsed.syntax_check_attempted, "{annotation}");
    }
    let source = shallow_strict_source("type Item='ordinary';const value=1");
    let parsed = parse_clean("proof.ts", &source);
    assert!(parsed.module_syntax_proved && parsed.syntax_check_attempted);
}

/// TypeScript runtime exports need export-validation evidence beyond this syntax slice.
#[test]
fn larger_module_syntax_keeps_typescript_runtime_exports_uncertain() {
    for tail in [
        "export default 1;const value=1",
        "const item=1;export {item};const value=1",
        "export const item=1;const value=1",
        "export * from './helper';const value=1",
        "export {item} from './helper';const value=1",
    ] {
        let source = shallow_strict_source(tail);
        assert!(parse_clean("proof.js", &source).module_syntax_proved);
        assert!(!parse_clean("proof.ts", &source).module_syntax_proved);
    }
    let source =
        shallow_strict_source("export type Item=number;export interface Shape{};const value=1");
    assert!(parse_clean("proof.ts", &source).module_syntax_proved);
    let assignment = include_str!(
        "../../../tests/fixtures/conditional-namespace-load/typescript-export-assignment.txt"
    );
    let source = shallow_strict_source(&format!("{assignment}const value=1"));
    for path in ["proof.ts", "proof.mts"] {
        assert_unproved_construction(&parse_clean(path, &source));
    }
}

/// Repeated checker list scans consume work even when the lists are siblings in the AST.
#[test]
fn larger_module_syntax_bounds_repeated_list_work() {
    let prefix = shallow_strict_source("");
    for (count, proved) in [(1, true), (128, false)] {
        let source = format!(
            "{prefix}function unused(a){{{}}}const value=1",
            "'use strict';".repeat(count)
        );
        assert_eq!(
            parse_clean("proof.js", &source).module_syntax_proved,
            proved
        );
    }
    for (count, proved) in [(1, true), (64, false)] {
        let source = format!(
            "{prefix}namespace {}{{{}}}const value=1",
            vec!["N"; count].join("."),
            "0;".repeat(128)
        );
        assert_eq!(
            parse_clean("proof.ts", &source).module_syntax_proved,
            proved
        );
    }
}

/// Private-name resolution rescans class elements, including keys without identifier names.
#[test]
fn larger_module_syntax_bounds_private_element_work() {
    for (count, attempted) in [(1, true), (128, false)] {
        let source = shallow_strict_source(&format!(
            "class Box{{{}#p=1;read(){{{}}}}};const value=1",
            "'field';".repeat(count),
            "this.#p;".repeat(count)
        ));
        for extension in ["js", "ts"] {
            let parsed = parse_clean(&format!("proof.{extension}"), &source);
            assert_eq!(parsed.syntax_check_attempted, attempted);
            assert_eq!(parsed.module_syntax_proved, attempted);
        }
    }
}

/// A strict script is not proof of the module grammar used for test files.
#[test]
fn larger_module_syntax_requires_module_mode() {
    let padding = "0;".repeat(512);
    for extension in ["js", "ts"] {
        for suffix in [
            include_str!("../../../tests/fixtures/conditional-namespace-load/sloppy-only-with.txt"),
            include_str!(
                "../../../tests/fixtures/conditional-namespace-load/sloppy-block-functions.txt"
            ),
        ] {
            let source = format!("{padding}{suffix}const value=1");
            let parsed = parse_clean(&format!("proof.{extension}"), &source);
            assert!(!parsed.syntax_check_attempted);
            assert!(!parsed.module_syntax_proved);
        }
    }
    let source = format!("'use strict';{padding}const value=1");
    assert!(!parse_clean("proof.js", &source).module_syntax_proved);
    let suffix =
        include_str!("../../../tests/fixtures/conditional-namespace-load/sloppy-await-binding.txt")
            .trim();
    let source = format!("{source};{suffix}");
    assert!(!parse_clean("proof.js", &source).module_syntax_proved);
    let source = format!("import {{}} from 'vitest';{padding}const value=1");
    assert!(parse_clean("proof.js", &source).module_syntax_proved);
}

/// Recorded declaration merging cannot establish runtime implementation uniqueness.
#[test]
fn larger_module_syntax_requires_unique_declarations() {
    let functions = include_str!(
        "../../../tests/fixtures/conditional-namespace-load/sloppy-block-functions.txt"
    );
    for suffix in [
        functions,
        "class Item{};class Item{};",
        "function item(){};var item;",
        "import {test as item} from 'vitest';const item=1;",
        "var item=1;var item=2;",
    ] {
        let source = format!(
            "import {{test}} from 'vitest';{}{suffix}const value=1",
            "0;".repeat(512)
        );
        assert!(!parse_clean("proof.ts", &source).module_syntax_proved);
    }
    assert!(
        parse_clean(
            "proof.ts",
            &shallow_strict_source("function item(){};const value=1")
        )
        .module_syntax_proved
    );
}

/// Wider syntax evidence preserves whole-source early errors and unsupported transforms.
#[test]
fn larger_module_syntax_preserves_refusals() {
    for tail in [
        "const unused=/(/;const value=1",
        "function unused(){return /(/;}const value=1",
        "const duplicate=0;const duplicate=1;const value=1",
        "function unused(){break;}const value=1",
        "if(false){import {test} from 'vitest';}const value=1",
        "using resource=null;const value=1",
        "class Inherited extends Object{};const value=1",
        "import('./unknown');const value=1",
        "@decorate class Decorated{};const value=1",
    ] {
        let source = shallow_strict_source(tail);
        let parsed = super::super::parse(Path::new("proof.ts"), &source).unwrap();
        assert_unproved_construction(&parsed);
    }
}

/// Depth and width are independently bounded while the former small admission is retained.
#[test]
fn larger_module_syntax_bounds_ancestry_work() {
    for (depth, proved) in [(128, true), (1024, false), (10_000, false)] {
        let source = format!(
            "import {{}} from 'vitest';{}0;const value=1",
            "await ".repeat(depth)
        );
        let parsed = parse_clean("proof.js", &source);
        assert_eq!(parsed.module_syntax_proved, proved, "depth={depth}");
    }
}

/// Syntax evidence cannot replace the operand's own initialization or read facts.
#[test]
fn larger_module_syntax_keeps_binding_completion_separate() {
    for tail in [
        "const value=missing",
        "const value=later;const later=1",
        "const value=invoke()",
    ] {
        let source = shallow_strict_source(tail);
        let parsed = parse_clean("proof.ts", &source);
        assert!(parsed.module_syntax_proved);
        assert_ne!(
            OperandProof::new(&parsed, usize::MAX).value(initializer(&parsed, "value"), &mut 4096),
            OperandCompletion::Proved
        );
    }
}

/// A wide module shared by independent syntax and resource properties.
fn shallow_strict_source(tail: &str) -> String {
    format!("import {{}} from 'vitest';{}{tail}", "0;".repeat(512))
}

/// Vary binding names, values and carried shapes while retaining the same read invariant.
#[test]
fn operand_completion_composes_binding_and_construction_facts() {
    use OperandCompletion::{Inert, Proved, Unknown};
    for binding in ["source", "renamed"] {
        for literal in [
            "0",
            "'label'",
            "false",
            "null",
            "function() { throw 1 }",
            "(x = missing()) => x",
        ] {
            for shape in [
                binding.to_owned(),
                format!("[{binding},, {binding}]"),
                format!("{{value:{binding}}}"),
                format!("({binding} as unknown)!"),
            ] {
                for (header, expected) in [
                    (format!("const {binding}={literal};"), Proved),
                    (format!("export const {binding}={literal};"), Proved),
                    (format!("let {binding}={literal};"), Unknown),
                    (
                        format!("import {{remote as {binding}}} from './dep';"),
                        Inert,
                    ),
                    (
                        format!("import type {{remote as {binding}}} from './dep';"),
                        Unknown,
                    ),
                ] {
                    let source = format!("{header}const value={shape}");
                    let parsed = parse_clean("proof.ts", &source);
                    assert_eq!(
                        OperandProof::new(&parsed, usize::MAX)
                            .value(initializer(&parsed, "value"), &mut 4096),
                        expected,
                        "{source}"
                    );
                }
            }
        }
    }
}

/// Mutation, erasure and executable operands cannot be promoted to completion evidence.
#[test]
fn operand_completion_refuses_unsupported_evaluation() {
    for source in [
        "const source=1;source=2;const value=source",
        "const value=source;const source=1",
        "declare const source:number;const value=source",
        "declare function source():void;const value=source",
        "import {source} from './dep';const value=source",
        "function source(){}function source(){}const value=source",
        "const source={};const value=source.x",
        "const value=missing()",
        "const value=[...[]]",
        "const value={...{}}",
        "const value={get x(){return 1}}",
        "const value={['x']:1}",
        "const value={__proto__:null}",
    ] {
        let parsed = parse_clean("proof.ts", source);
        assert_eq!(
            OperandProof::new(&parsed, usize::MAX).value(initializer(&parsed, "value"), &mut 4096),
            OperandCompletion::Unknown,
            "{source}"
        );
    }
}

/// A cached symbol cannot turn a second read at an unproved initialization position into a fact.
#[test]
fn operand_completion_caches_reads_at_their_own_positions() {
    let source =
        "const source=1;const good=source;function f(){const early=source}const last=source";
    let parsed = parse_clean("proof.ts", source);
    let mut proof = OperandProof::new(&parsed, usize::MAX);
    for _ in 0..2 {
        for (name, expected) in [
            ("good", OperandCompletion::Proved),
            ("early", OperandCompletion::Inert),
            ("last", OperandCompletion::Proved),
        ] {
            assert_eq!(proof.value(initializer(&parsed, name), &mut 4096), expected);
        }
    }
    assert_eq!(proof.reads.len(), 3);
}

/// Dynamic name environments retain the old construction result without proving a read.
#[test]
fn operand_completion_keeps_dynamic_reads_uncertain() {
    let source = "const source=1;eval('');const value=source";
    let parsed = parse_clean("proof.ts", source);
    assert!(parsed.scopes.reads_global_eval());
    assert_eq!(
        OperandProof::new(&parsed, usize::MAX).value(initializer(&parsed, "value"), &mut 4096),
        OperandCompletion::Inert
    );
}

/// Wide sparse arrays and wrapper stripping spend work before constructing a success.
#[test]
fn operand_completion_charges_structure_and_keeps_limits_sticky() {
    for expression in [
        format!("[{}]", ",".repeat(128)),
        format!("1{}", " as number".repeat(128)),
    ] {
        let source = format!("const value={expression};const literal=1");
        let parsed = parse_clean("proof.ts", &source);
        let node = initializer(&parsed, "value");
        assert_eq!(
            OperandProof::new(&parsed, usize::MAX).value(node, &mut 4096),
            OperandCompletion::Proved
        );
        let mut proof = OperandProof::new(&parsed, 64);
        assert_eq!(proof.value(node, &mut 4096), OperandCompletion::Limit);
        assert_eq!(
            proof.value(initializer(&parsed, "literal"), &mut 4096),
            OperandCompletion::Limit
        );
    }
}

/// Strict expression limits stay local, while actual source-work exhaustion stays sticky.
#[test]
fn operand_expression_limits_preserve_source_work() {
    let parsed = parse_clean("proof.ts", "const value=[1,2,3];const literal=1");
    let mut proof = OperandProof::new(&parsed, 128);
    for _ in 0..2 {
        assert_eq!(
            proof.value(initializer(&parsed, "value"), &mut 2),
            OperandCompletion::Limit
        );
        assert!(!proof.limited());
        assert_eq!(
            proof.value(initializer(&parsed, "literal"), &mut 4096),
            OperandCompletion::Proved
        );
    }
    let mut legacy = OperandProof::new(&parsed, 128);
    assert!(!legacy.construction(initializer(&parsed, "value"), &mut 2));
    assert!(legacy.limited());
}

/// Cached read facts reuse work while every alias continues spending its logical visits.
#[test]
fn operand_binding_facts_reuse_bounded_source_work() {
    let source = include_str!("../../../fixtures/oracle/runner-binding-facts/runner.ts");
    let parsed = parse_clean("runner.ts", source);
    let node = initializer(&parsed, "a127");
    let mut proof = OperandProof::new(&parsed, usize::MAX);
    let mut left = 4096;
    assert_eq!(proof.value(node, &mut left), OperandCompletion::Proved);
    let steps = 4096 - left;
    assert_eq!(steps, 128);
    let work = usize::MAX - proof.left;
    let before = proof.left;
    left = 4096;
    assert_eq!(proof.value(node, &mut left), OperandCompletion::Proved);
    assert_eq!(4096 - left, steps);
    assert!(before - proof.left <= steps * 4);
    let nodes = parsed.tree.nodes().count();
    assert!(work < nodes * 8, "work={work}, nodes={nodes}");
    let symbols = parsed.scopes.symbols().count();
    assert!(proof.declarations.as_ref().unwrap().len() <= symbols);
    assert!(proof.symbols.len() <= symbols && proof.unwritten.len() <= symbols);
    assert_eq!(proof.reads.len(), 127);
    println!(
        "alias proof: {steps} visits, {work} cold work, {} warm work, {nodes} source nodes",
        before - proof.left
    );
    for budget in [0, 1, work - 1, work, work + 1] {
        let mut bounded = OperandProof::new(&parsed, budget);
        assert_eq!(
            bounded.value(node, &mut 4096),
            if budget < work {
                OperandCompletion::Limit
            } else {
                OperandCompletion::Proved
            },
            "budget={budget}"
        );
    }
}

/// Recorded writes are queried once and then charged as a single lookup.
#[test]
fn operand_binding_write_facts_are_reused() {
    let parsed = parse_clean("proof.ts", "const source=1;const value=source");
    let symbol = parsed
        .scopes
        .symbols()
        .find(|&s| parsed.scopes.symbol(s).name == "source")
        .unwrap();
    let mut proof = OperandProof::new(&parsed, usize::MAX);
    assert!(proof.unwritten(symbol));
    let before = proof.left;
    assert!(proof.unwritten(symbol));
    assert_eq!(before - proof.left, 1);
}

/// Moving the legacy construction proof preserves its logical, cold and warm work bounds.
#[test]
fn operand_construction_retains_legacy_work() {
    let source = include_str!("../../../fixtures/oracle/runner-binding-facts/runner.ts");
    let parsed = parse_clean("runner.ts", source);
    let node = initializer(&parsed, "a127");
    let mut proof = OperandProof::new(&parsed, usize::MAX);
    let mut left = 4096;
    assert!(proof.construction(node, &mut left));
    let steps = 4096 - left;
    assert_eq!(steps, 128);
    let work = usize::MAX - proof.remaining();
    let before = proof.remaining();
    left = 4096;
    assert!(proof.construction(node, &mut left));
    assert_eq!(4096 - left, steps);
    assert!(before - proof.remaining() <= steps * 2);
    assert!(work < parsed.tree.nodes().count() * 4);
    assert!(proof.reads.is_empty());
    let mut short = OperandProof::new(&parsed, work - 1);
    assert!(!short.construction(node, &mut 4096));
    assert!(short.limited());
}

/// Elisions spend proof work while the logical bound counts actual expression nodes.
#[test]
fn operand_construction_charges_array_holes() {
    for (array, nodes, work) in [("[]", 1, 1), ("[,,,,]", 1, 5), ("[0,0,0,0]", 5, 5)] {
        let parsed = parse_clean("array.ts", &format!("const value = {array}"));
        let value = initializer(&parsed, "value");
        let mut proof = OperandProof::new(&parsed, work);
        let mut left = nodes;
        assert!(proof.construction(value, &mut left), "{array}");
        assert_eq!(proof.remaining(), 0, "{array}");
        assert_eq!(left, 0, "{array}");

        let mut short = OperandProof::new(&parsed, work - 1);
        left = nodes;
        assert!(!short.construction(value, &mut left), "{array}");
        assert!(short.limited(), "{array}");
    }
}
