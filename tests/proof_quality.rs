//! Meaningful source forms exercise the existing shared proof and dialect facts.
use std::path::Path;
use vitest_dedup::framework::vitest::DIALECT;
use vitest_dedup::lang;

/// A single real callback keeps empty, placeholder and ordinary-body controls independent.
#[test]
fn placeholder_recognition_preserves_ordinary_bodies_and_return_shapes() {
    for (callback, expected) in [
        ("() => {}", true),
        ("() => { return; }", true),
        ("() => null", true),
        ("() => undefined", true),
        ("() => void 0", true),
        ("() => void 1", false),
        ("() => { return null; }", true),
        ("() => { const value = 1; }", false),
        ("() => { one(); two(); }", false),
        ("() => Promise.resolve()", true),
        ("() => Promise.resolve(1)", false),
        ("() => expect(true).toBe(true)", true),
        ("() => expect(false).toBe(true)", false),
        ("() => toBe(true)", false),
        ("() => owned['todo']()", false),
        ("async () => await expect(true).toBe(true)", false),
    ] {
        let source = format!("const callback = {callback};");
        let parsed = lang::parse(Path::new("callback.ts"), &source).unwrap();
        let callbacks: Vec<_> = parsed
            .tree
            .nodes()
            .filter(|&node| parsed.tree.kind(node) == "ArrowFunctionExpression")
            .collect();
        assert_eq!(callbacks.len(), 1, "{source}");
        assert_eq!(
            (DIALECT.placeholder)(&parsed.tree, callbacks[0]),
            expected,
            "{source}"
        );
    }
}

/// Only a normally completed, effect-free statement supplies the existing proof.
#[test]
fn shared_completion_proof_consumes_loop_labels_and_finalizers_without_widening_effects() {
    for (statement, expected) in [
        ("if (true) {}", true),
        ("for (;;) { break; }", true),
        ("for (;;) { continue; }", false),
        ("for (const item of []) {}", true),
        ("try {} finally {}", true),
        ("outer: for (;;) { try { break outer; } finally {} }", true),
        ("try {} catch {}", false),
        ("return;", false),
        ("{ let introduced; }", false),
        ("if (owned.value) {}", false),
        ("owned();", false),
    ] {
        let source = format!("function body() {{ {statement} }}");
        let parsed = lang::parse(Path::new("completion.ts"), &source).unwrap();
        let functions = parsed.tree.list(parsed.tree.root(), "body");
        assert_eq!(functions.len(), 1, "{source}");
        let body = parsed.tree.child(functions[0].unwrap(), "body").unwrap();
        let statements = parsed.tree.list(body, "body");
        assert_eq!(statements.len(), 1, "{source}");
        assert_eq!(
            lang::completes_inertly(&parsed.tree, &parsed.scopes, statements[0].unwrap()),
            expected,
            "{source}"
        );
    }
}
