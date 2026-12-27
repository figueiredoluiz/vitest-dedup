//! Caller lifecycle admission uses the shared lexical-reset proof.

use super::*;

const RUNNER: &str = include_str!("../../../../fixtures/oracle/caller-hook-reset/runner.ts");
const CALLER: &str = include_str!("../../../../fixtures/oracle/caller-hook-reset/one.test.ts");

/// Owned runtime inputs retain all cases and their positive duplicate control.
#[test]
fn proved_module_hooks_retain_runner_comparisons() {
    let mut results = corpora(
        &[
            ("runner.ts", RUNNER),
            ("one.test.ts", CALLER),
            (
                "two.test.ts",
                include_str!("../../../../fixtures/oracle/caller-hook-reset/two.test.ts"),
            ),
        ],
        &["one.test.ts", "two.test.ts"],
    );
    assert_eq!(results.len(), 2);
    for corpus in &results {
        assert_eq!(corpus.tests.len(), 3);
        assert!(corpus.exclusions().is_empty(), "{:?}", corpus.exclusions());
    }
    let key = |corpus: &FileCorpus| {
        corpus
            .tests
            .iter()
            .find(|test| test.title.as_deref() == Some("first"))
            .unwrap()
            .module_key
    };
    assert_ne!(key(&results[0]), key(&results[1]));
    assert_eq!(duplicate_count("one.test.ts", results.remove(0)), 1);
    assert_eq!(duplicate_count("two.test.ts", results.remove(0)), 1);
}

/// API aliases, erased types and local helpers retain the same admitted invariant.
#[test]
fn caller_hook_routes_share_the_reset_proof() {
    for anchor in [
        "beforeEach,",
        "beforeEach(()",
        "import { install } from './runner'",
        "install()",
    ] {
        assert_eq!(
            CALLER.matches(anchor).count(),
            1,
            "fixture anchor: {anchor}"
        );
    }
    let local = "function install() { test('first', () => { expect(1).toBe(1) }); test('second', () => { expect(1).toBe(1) }); }";
    for source in [
        CALLER.to_owned(),
        CALLER
            .replace("beforeEach,", "beforeEach as setup,")
            .replace("beforeEach(()", "setup(()"),
        format!("interface Erased {{ value: number }}\n{CALLER}"),
        CALLER.replace("import { install } from './runner'", local),
        CALLER
            .replace("beforeEach,", "describe, beforeEach,")
            .replace("install()", "describe('suite', () => { install() })"),
    ] {
        let corpus = read(&source);
        assert_eq!(corpus.tests.len(), 3, "{source}");
        assert!(corpus.exclusions().is_empty(), "{source}");
        assert_eq!(duplicate_count("case.test.ts", corpus), 1, "{source}");
    }
}

/// Returned factory registrations pass through the same caller proof and context transport.
#[test]
fn returned_calls_retain_proved_caller_hooks() {
    let source = include_str!("../../../../fixtures/oracle/caller-hook-reset/factory.test.ts");
    let corpus = read(source);
    assert_eq!(corpus.tests.len(), 3);
    assert!(corpus.exclusions().is_empty());
    assert_eq!(duplicate_count("case.test.ts", corpus), 1);
}

/// A differing helper body stays distinct while the equivalent helper control remains detected.
#[test]
fn caller_hooks_do_not_widen_body_equivalence() {
    let changed = RUNNER.replace(
        "test('second', () => { expect(1).toBe(1) })",
        "test('second', () => { expect(2).toBe(2) })",
    );
    assert_ne!(changed, RUNNER);
    let corpus = corpora(
        &[("runner.ts", &changed), ("case.test.ts", CALLER)],
        &["case.test.ts"],
    )
    .remove(0);
    assert_eq!(corpus.tests.len(), 3);
    assert!(corpus.exclusions().is_empty());
    assert_eq!(duplicate_count("case.test.ts", corpus), 0);
    assert_eq!(duplicate_count("case.test.ts", read(CALLER)), 1);
}

/// A changed reset must participate in every comparison context, even at the same caller path.
#[test]
fn caller_effect_changes_cannot_borrow_comparison_identity() {
    let first = read(CALLER);
    let changed = read(&CALLER.replace("ready = 1", "ready = 2"));
    for corpus in [&first, &changed] {
        assert_eq!(corpus.tests.len(), 3);
        assert!(corpus.exclusions().is_empty());
    }
    let keys = |corpus: &FileCorpus| {
        let test = corpus
            .tests
            .iter()
            .find(|test| test.title.as_deref() == Some("first"))
            .unwrap();
        (
            test.key,
            test.module_key,
            test.similarity_key,
            test.parameterization_key,
            test.subsumption_key,
        )
    };
    let a = keys(&first);
    let b = keys(&changed);
    assert_ne!(a.0, b.0);
    assert_ne!(a.1, b.1);
    assert_ne!(a.2, b.2);
    assert!(a.3.zip(b.3).is_some_and(|(a, b)| a != b));
    assert!(a.4.zip(b.4).is_some_and(|(a, b)| a != b));
    assert_eq!(duplicate_count("case.test.ts", changed), 1);
}

/// Unsupported phases, effects, registration shapes and scheduling keep the whole batch refused.
#[test]
fn uncertain_caller_hooks_stay_unproved() {
    let hook = "beforeEach(() => { ready = 1 })";
    for source in [
        CALLER.replace("beforeEach", "afterEach"),
        CALLER.replace("beforeEach", "beforeAll"),
        CALLER.replace(hook, "beforeEach(async () => { ready = 1 })"),
        CALLER.replace(hook, "beforeEach(() => { ready += 1 })"),
        CALLER.replace(hook, "beforeEach(() => { ready = Date.now() })"),
        CALLER.replace(hook, "beforeEach(() => { ready = 1 }, 100)"),
        CALLER.replace("let ready = 0", "declare let ready: number"),
        CALLER.replace("let ready = 0", "const ready = 0"),
        CALLER.replace("let ready = 0", "var ready = 0"),
        CALLER.replace(
            hook,
            "describe('suite', () => { beforeEach(() => { ready = 1 }); install() })",
        ),
        CALLER.replace("test('caller', ()", "test('caller', async ()"),
    ] {
        let corpus = read(&source);
        assert!(!corpus.tests.is_empty(), "{source}");
        assert!(
            corpus.tests.iter().all(|test| test.exclusion.is_some()),
            "{source}"
        );
        assert!(
            owned_findings("case.test.ts", corpus).findings.is_empty(),
            "{source}"
        );
    }
    let asynchronous = RUNNER.replace("test('first', ()", "test('first', async ()");
    let corpus = corpora(
        &[("runner.ts", &asynchronous), ("case.test.ts", CALLER)],
        &["case.test.ts"],
    )
    .remove(0);
    assert_eq!(corpus.tests.len(), 2);
    assert!(corpus.tests.iter().all(|test| test.exclusion.is_some()));
}

/// Wide hook populations spend the same caller allowance before normalization or helper reads.
#[test]
fn caller_hook_work_is_bounded() {
    let source = CALLER.replace(
        "beforeEach(() => { ready = 1 })",
        &"beforeEach(() => { ready = 1 })\n".repeat(800),
    );
    let corpus = read(&source);
    assert_eq!(corpus.tests.len(), 2);
    assert!(corpus.tests.iter().all(|test| test.exclusion.is_some()));
    assert!(owned_findings("case.test.ts", corpus).findings.is_empty());
}

/// Read exactly one caller using the permanent owned runner source.
fn read(source: &str) -> FileCorpus {
    let mut results = corpora(
        &[("runner.ts", RUNNER), ("case.test.ts", source)],
        &["case.test.ts"],
    );
    assert_eq!(results.len(), 1);
    results.remove(0)
}
