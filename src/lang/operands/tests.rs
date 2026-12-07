//! Completion, uncertainty and bounded-work contracts over permanent owned inputs.

use super::*;
use std::path::Path;

/// Parse a source without letting recovered syntax satisfy a proof assertion.
fn parse_clean(path: &str, source: &str) -> Parsed {
    let parsed = super::super::parse(Path::new(path), source).unwrap();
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
        ("proof.js", format!("{}const value=1", "0;".repeat(1024))),
    ] {
        assert_unproved_construction(&parse_clean(path, &source));
    }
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
