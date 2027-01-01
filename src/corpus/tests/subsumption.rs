//! Corpus regression controls.
use super::*;

/// The permanent owned positive is extracted before its directional finding is inspected.
#[test]
fn subsumption_owned_positive_reaches_final_findings() {
    let source = include_str!("../../../fixtures/duplicates/subsumed-smoke-subset.test.ts");
    let corpus = corpora(&[("a.test.ts", source)], &["a.test.ts"]).remove(0);
    assert_eq!(corpus.tests.len(), 2);
    assert!(corpus
        .tests
        .iter()
        .all(|case| case.exclusion.is_none() && case.trace_complete));
    let config = subsumption_config();
    let result = crate::rules::run(&[("a.test.ts".into(), corpus.tests)], &config);
    let findings: Vec<_> = result
        .findings
        .iter()
        .filter(|f| f.rule == crate::model::Rule::SubsumedTest)
        .collect();
    assert_eq!(findings.len(), 1);
    assert_eq!(
        findings[0].titles,
        [
            "cart > applies the coupon",
            "cart > applies the coupon and recalculates"
        ]
    );
}

/// The permanent placeholder regression retains extraction while refusing the new rule.
#[test]
fn subsumption_placeholder_is_not_evidence() {
    let source = include_str!("../../../fixtures/duplicates/not-subsumed-placeholder.test.ts");
    let corpus = corpora(&[("a.test.ts", source)], &["a.test.ts"]).remove(0);
    assert_eq!(corpus.tests.len(), 2);
    assert!(corpus
        .tests
        .iter()
        .all(|case| case.exclusion.is_none() && case.trace_complete));
    assert!(corpus.tests[0].subsumption_key.is_none());
    assert!(corpus.tests[1].subsumption_key.is_some());
    let config = subsumption_config();
    let result = crate::rules::run(&[("a.test.ts".into(), corpus.tests)], &config);
    assert!(result
        .findings
        .iter()
        .all(|f| f.rule != crate::model::Rule::SubsumedTest));
}

/// Placeholder spellings are refused while a one-event assertion about real data is retained.
#[test]
fn subsumption_placeholder_family_and_retention() {
    for body in [
        "() => null",
        "() => undefined",
        "() => void 0",
        "() => todo()",
        "() => pending()",
        "() => Promise.resolve()",
        "async () => await pending()",
        "() => { return expect(true).toBe(true) }",
        "function () { expect(true).toBe(true) }",
    ] {
        let source = format!("import {{test, expect}} from 'vitest'; test('stub', {body});");
        let corpus = corpora(&[("a.test.ts", &source)], &["a.test.ts"]).remove(0);
        assert_eq!(corpus.tests.len(), 1, "{body}");
        assert!(corpus.tests[0].subsumption_key.is_none(), "{body}");
    }
    let source = "import {test,expect} from 'vitest'; test('real',()=>expect(value).toBe(true));";
    let corpus = corpora(&[("a.test.ts", source)], &["a.test.ts"]).remove(0);
    assert_eq!(corpus.tests.len(), 1);
    assert!(corpus.tests[0].subsumption_key.is_some());
}

/// A larger trace can subsume a smaller one only on the same invocation schedule.
#[test]
fn subsumption_requires_equal_repeat_counts() {
    let source = "import {test, expect} from 'vitest';
        test('short', {repeats: 1}, () => {expect(value).toBe(1)});
        test('long', {repeats: 2}, () => {expect(value).toBe(1);expect(other).toBe(2)});";
    assert_eq!(subsumption_claim_count(source, 2), 0);
    assert_eq!(
        subsumption_claim_count(&source.replace("repeats: 1", "repeats: 2"), 2),
        1
    );
}

/// A wrapped skip marks its test inert and a wrapped suite withholds subsumption for its child.
#[test]
fn wrapped_options_mark_inert_cases() {
    let tests = by_title(include_str!(
        "../../../fixtures/recall/subsumed-test-wrapped-options/run.test.ts"
    ));
    assert_eq!(tests.len(), 8);
    assert!(tests.values().all(|case| case.exclusion.is_none()));
    assert!(tests["skipped larger"].inert);
    assert!(tests["pending larger"].subsumption_key.is_none());
    assert!(!tests["running larger"].inert);
}

/// An undefined override under an explicit suite count depends on runner merge semantics.
#[test]
fn repeat_overrides_need_proven_counts() {
    let tests = by_title(
        "import {test, describe, expect} from 'vitest';
        const count = 2 as const;
        describe('outer', {repeats: count}, () => {
            test('inherited', () => expect(1).toBe(1));
            test('fixed', {repeats: 2}, () => expect(1).toBe(1));
            test('undefined', {repeats: undefined}, () => expect(1).toBe(1));
            test('invalid', {repeats: -1}, () => expect(1).toBe(1));
            test('timed', () => expect(1).toBe(1), 120_000 * 3);
        });",
    );
    assert_eq!(tests.len(), 5);
    for title in ["inherited", "fixed", "timed"] {
        assert_eq!(tests[title].exclusion, None);
    }
    assert_eq!(tests["inherited"].key, tests["fixed"].key);
    for title in ["undefined", "invalid"] {
        assert_eq!(tests[title].exclusion, Some(Exclusion::UnprovedRepeatCount));
    }
}

/// Fixture-provider identity must participate even when the callback only reads a fixture name.
#[test]
fn subsumption_fixture_provider_identity() {
    let source =
        include_str!("../../../fixtures/duplicates/not-subsumed-different-fixtures.test.ts");
    assert_eq!(subsumption_claim_count(source, 2), 0);
    let same_provider = source.replace("pro('b'", "free('b'");
    assert_eq!(subsumption_claim_count(&same_provider, 2), 1);
}

/// Unknown row populations never anchor this rule, including identical sources and both APIs.
#[test]
fn subsumption_unknown_tables_are_refused() {
    let source =
        include_str!("../../../fixtures/duplicates/not-subsumed-unresolved-tables.test.ts");
    assert_eq!(subsumption_claim_count(source, 3), 0);
    let tagged = "import {test,expect} from 'vitest'; test.each`n\n${1}`('a',({n})=>{expect(n).toBe(1)}); test.each`n\n${2}`('b',({n})=>{expect(n).toBe(1);expect(n).toBe(2)});";
    assert_eq!(subsumption_claim_count(tagged, 2), 0);
    for api in ["each", "for"] {
        let same_source = source
            .replace("loadB())", "loadA())")
            .replace("test.each", &format!("test.{api}"));
        assert_eq!(subsumption_claim_count(&same_source, 3), 0);
    }
}

/// Fully resolved rows retain manual comparisons while different conditions remain separate.
#[test]
fn subsumption_bound_rows_and_conditions() {
    let source = "import {test,expect} from 'vitest'; test.each([1])('a',()=>{expect(value).toBe(1)}); test('b',()=>{expect(value).toBe(1);expect(other).toBe(2)});";
    assert_eq!(subsumption_claim_count(source, 2), 1);
    let conditional = "import {test,expect} from 'vitest'; test.skipIf(first)('a',()=>{expect(value).toBe(1)});test.skipIf(second)('b',()=>{expect(value).toBe(1);expect(other).toBe(2)});";
    assert_eq!(subsumption_claim_count(conditional, 2), 0);
}

/// The owned source stays silent, and removing only its failure markers makes every pair fire.
#[test]
fn subsumption_refuses_expected_failure_in_either_direction() {
    let source = include_str!("../../../fixtures/duplicates/not-subsumed-expected-failure.test.ts");
    assert_eq!(subsumption_claim_count(source, 10), 0);
    let plain = source
        .replace("test.fails(", "test(")
        .replace(", { fails: true }", "");
    assert_eq!(subsumption_claim_count(&plain, 10), 5);
}

/// Every spelling of an expected failure reaches the refusal; a one-edit plain twin fires.
#[test]
fn subsumption_expected_failure_spellings() {
    for (large, plain) in [
        ("test.fails.each([[1]])", "test.each([[1]])"),
        ("test.concurrent.fails", "test.concurrent"),
        ("my.fails", "my"),
    ] {
        let source = format!(
            "import {{test,expect}} from 'vitest'; const my = test.extend({{}}); \
             {}('a',()=>{{expect(value).toBe(1)}}); \
             {large}('b',()=>{{expect(value).toBe(1);expect(other).toBe(2)}});",
            large.split('.').next().unwrap()
        );
        assert_eq!(subsumption_claim_count(&source, 2), 0, "{large}");
        let twin = source.replace(large, plain);
        assert_eq!(subsumption_claim_count(&twin, 2), 1, "{plain}");
    }
    for suite in [
        "describe('o',{fails:true},()=>{describe('i',()=>{BODY})})",
        "describe.each([[1]])('o',{fails:true},()=>{BODY})",
    ] {
        let body = "test('a',()=>{expect(value).toBe(1)});\
                    test('b',()=>{expect(value).toBe(1);expect(other).toBe(2)});";
        let source = format!(
            "import {{test,describe,expect}} from 'vitest'; {}",
            suite.replace("BODY", body)
        );
        assert_eq!(subsumption_claim_count(&source, 2), 0, "{suite}");
        let twin = source.replace("fails:true", "fails:false");
        assert_eq!(subsumption_claim_count(&twin, 2), 1, "{suite}");
    }
}

/// Options that keep the expected outcome leave the pair comparable.
#[test]
fn subsumption_keeps_options_that_expect_to_pass() {
    for options in ["{ fails: false }", "{ retry: 2 }"] {
        let source = format!(
            "import {{test,expect}} from 'vitest'; test('a',()=>{{expect(value).toBe(1)}}); \
             test('b',{options},()=>{{expect(value).toBe(1);expect(other).toBe(2)}});"
        );
        assert_eq!(subsumption_claim_count(&source, 2), 1, "{options}");
    }
}

/// Computed callees and awaited assertions are not additional placeholder admissions.
#[test]
fn subsumption_placeholder_static_boundary() {
    for body in [
        "() => handlers[pending]()",
        "async () => await expect(true).toBe(true)",
    ] {
        let source = format!("import {{test,expect}} from 'vitest'; test('a', {body});");
        let corpus = corpora(&[("a.test.ts", &source)], &["a.test.ts"]).remove(0);
        assert_eq!(corpus.tests.len(), 1);
        assert!(corpus.tests[0].subsumption_key.is_some(), "{body}");
    }
}
