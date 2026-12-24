//! A reached inert call is a source-local AST fact, independently of caller admission.

use std::path::Path;
use vitest_dedup::lang::{self, NodeId, Parsed};

/// Locate exactly one owned expression instead of relying on tree iteration order.
fn expression(parsed: &Parsed, source: &str, text: &str) -> NodeId {
    let nodes: Vec<_> = parsed
        .tree
        .nodes()
        .filter(|&node| {
            let span = parsed.tree.span(node);
            &source[span.start as usize..span.end as usize] == text
                && matches!(
                    parsed.tree.kind(node),
                    "CallExpression" | "ParenthesizedExpression" | "Literal"
                )
        })
        .collect();
    assert_eq!(nodes.len(), 1, "{text}: {source}");
    nodes[0]
}

/// Check the public proof against a source/shape pair with a bounded shared allowance.
fn check(source: &str, text: &str, expected: bool) {
    let parsed = lang::parse(Path::new("case.ts"), source).unwrap();
    let node = expression(&parsed, source, text);
    let mut work = 1_000_000;
    assert_eq!(
        lang::call_completes_inertly(&parsed, node, &mut work),
        expected,
        "{source}"
    );
    assert!(work <= 1_000_000);
}

/// The same owned input is used by the runtime collection oracle and the shared AST proof.
#[test]
fn owned_call_has_inert_normal_completion() {
    let source = include_str!("../fixtures/oracle/closed-caller-inert-call/ordinary.test.ts");
    check(source, "prepare()", true);
}

/// A replaced array iterator can run code even when the loop body is inert.
#[test]
fn iterator_protocol_is_not_an_inert_invocation() {
    let source = include_str!("../fixtures/oracle/closed-caller-inert-call/iterator.test.ts");
    check(source, "prepare()", false);
}

/// Names, declaration order and erased expression wrappers retain the same reached-call fact.
#[test]
fn generated_declaration_routes_preserve_completion() {
    for name in ["prepare", "differentName", "$local"] {
        for body in ["", ";", "1;", "1n;", "{false;}"] {
            for declaration in [
                format!("function {name}(){{{body}}}"),
                format!("export function {name}(){{{body}}}"),
                format!("export default function {name}(){{{body}}}"),
            ] {
                for call in [format!("{name}()"), format!("({name} as typeof {name})()")] {
                    check(&format!("{declaration};{call};"), &call, true);
                    check(&format!("{call};{declaration}"), &call, true);
                }
            }
        }
    }
}

/// A stable name never stands in for argument, lifecycle, body or initialization proofs.
#[test]
fn unproved_invocations_remain_uncertain() {
    for (source, call) in [
        ("target();", "target()"),
        ("const target=()=>{};target();", "target()"),
        ("const target=function(){};target();", "target()"),
        ("function target(){};const alias=target;alias();", "alias()"),
        ("const target={run(){}};target.run();", "target.run()"),
        ("import {target} from './runner';target();", "target()"),
        ("declare function target():void;target();", "target()"),
        ("function target(){};target?.();", "target?.()"),
        ("function target(){};target(1);", "target(1)"),
        ("function target(){};target(...[]);", "target(...[])"),
        ("function target(value){};target();", "target()"),
        ("function target(value=unknown()){};target();", "target()"),
        ("function target(...values){};target();", "target()"),
        ("async function target(){};target();", "target()"),
        ("function* target(){};target();", "target()"),
        ("function target(){return;};target();", "target()"),
        ("function target(){return 1;};target();", "target()"),
        ("function target(){throw 1;};target();", "target()"),
        ("function target(){unknown;};target();", "target()"),
        (
            "function target(){globalThis.changed=1;};target();",
            "target()",
        ),
        ("function target(){unknown();};target();", "target()"),
        ("function target(){target();};target( );", "target( )"),
        ("function target(){while(true){}};target();", "target()"),
        (
            "function target(){};target=()=>{throw 1};target();",
            "target()",
        ),
        ("function target(){};{let target;target();}", "target()"),
        ("if(true){function target(){};target();}", "target()"),
        ("eval('');function target(){};target();", "target()"),
        ("function target(){/a/;};target();", "target()"),
    ] {
        check(source, call, false);
    }
}

/// Unsupported source syntax and non-call nodes cannot establish a completion fact.
#[test]
fn syntax_and_node_eligibility_precede_proofs() {
    check("function target(){};1;", "1", false);
    let source = "function target(){};target();";
    let parsed = lang::parse(Path::new("case.cts"), source).unwrap();
    let node = expression(&parsed, source, "target()");
    assert!(!lang::call_completes_inertly(&parsed, node, &mut 1_000_000));
}

/// Repeated calls consume the supplied allowance rather than creating fresh per-call work.
#[test]
fn work_is_debited_across_repeated_and_deep_proofs() {
    for width in [0, 128] {
        for depth in [0, 24] {
            let call = format!("{}target(){}", "(".repeat(depth), ")".repeat(depth));
            let source = format!("{}function target(){{}};{call};", "0;".repeat(width));
            let parsed = lang::parse(Path::new("case.ts"), &source).unwrap();
            let node = expression(&parsed, &source, &call);
            let mut work = 1_000_000;
            assert!(lang::call_completes_inertly(&parsed, node, &mut work));
            let spent = 1_000_000 - work;
            assert!(spent > 0);
            let previous = work;
            assert!(lang::call_completes_inertly(&parsed, node, &mut work));
            assert_eq!(previous - work, spent);
            let mut exact = spent;
            assert!(lang::call_completes_inertly(&parsed, node, &mut exact));
            assert_eq!(exact, 0);
            assert!(!lang::call_completes_inertly(
                &parsed,
                node,
                &mut (spent - 1)
            ));
            assert!(!lang::call_completes_inertly(&parsed, node, &mut 0));
        }
    }
}
