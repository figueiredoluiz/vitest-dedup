//! Effective caller owners constrain mock lifetime and helper-suite uncertainty.

use super::*;

const HELPER: &str =
    include_str!("../../../../../fixtures/oracle/caller-lifecycle-complete/scoped-runner.ts");

/// A teardown must cover the mock's whole lifetime, while per-test setup protects its own owner.
#[test]
fn sibling_history_cannot_be_hidden_by_teardown() {
    let source = include_str!(
        "../../../../../fixtures/oracle/caller-lifecycle-complete/mock-sibling-first.test.ts"
    );
    for source in [
        source.to_owned(),
        source.replace("mock.mockClear()", "vi.clearAllMocks()"),
    ] {
        let corpus = caller(&source);
        assert_eq!(corpus.tests.len(), 4);
        assert!(!corpus.exclusions().is_empty());
        assert_rule_absent(owned_findings("case.test.ts", corpus), Rule::DuplicateTest);
        let before = source.replace("afterEach(()", "beforeEach(()").replace(
            "test('first', () => { expect(mock).toHaveBeenCalledTimes(1)",
            "test('first', () => { expect(mock).toHaveBeenCalledTimes(0)",
        );
        let corpus = caller(&before);
        assert_eq!(corpus.tests.len(), 5);
        assert!(corpus.exclusions().is_empty());
        assert_eq!(duplicate_count("case.test.ts", corpus), 2);
    }
    let independent = include_str!(
        "../../../../../fixtures/oracle/caller-lifecycle-complete/mock-independent-first.test.ts"
    );
    let corpus = caller(independent);
    assert_eq!(corpus.tests.len(), 5);
    assert!(corpus.exclusions().is_empty());
    assert_eq!(duplicate_count("case.test.ts", corpus), 2);
}

/// Caller-suite reset coverage cannot leak sideways into a sibling invocation owner.
#[test]
fn sibling_reset_cannot_protect_local_helper_history() {
    let source =
        include_str!("../../../../../fixtures/oracle/caller-lifecycle-complete/local-mock.test.ts");
    let reset = "  afterEach(() => { vi.clearAllMocks() })";
    assert_eq!(source.matches(reset).count(), 1);
    let sibling = source.replace(
        reset,
        "  describe('sibling', () => { afterEach(() => { vi.clearAllMocks() }) })",
    );
    let corpus = caller(&sibling);
    assert_eq!(corpus.tests.len(), 4);
    assert!(!corpus.exclusions().is_empty());
    assert_eq!(
        corpus
            .tests
            .iter()
            .filter(|case| case.origin.is_some())
            .count(),
        0
    );
    assert!(corpus
        .tests
        .iter()
        .any(|case| case.exclusion == Some(Exclusion::RegisteredElsewhere)));
    assert_rule_absent(owned_findings("case.test.ts", corpus), Rule::DuplicateTest);
}

/// Both inner write values retain the existing atomic refusal for helper-owned suites.
#[test]
fn internal_suite_does_not_change_outer_participant_keys() {
    let source = include_str!(
        "../../../../../fixtures/oracle/caller-lifecycle-complete/helper-nested-scope.test.ts"
    );
    assert_eq!(HELPER.matches("ready = 1").count(), 1);
    assert_eq!(HELPER.matches("expect(ready).toBe(1)").count(), 2);
    let other = HELPER
        .replace("ready = 1", "ready = 2")
        .replace("expect(ready).toBe(1)", "expect(ready).toBe(2)");
    for helper in [HELPER, other.as_str()] {
        let corpus = diagnostic(source, ("scoped-runner.ts", helper));
        assert_eq!(corpus.tests.len(), 3);
        assert!(corpus.tests.iter().all(|case| case.origin.is_none()));
        assert!(corpus
            .tests
            .iter()
            .any(|case| case.exclusion == Some(Exclusion::RegisteredElsewhere)));
        assert_rule_absent(owned_findings("case.test.ts", corpus), Rule::DuplicateTest);
    }
}

/// An inner global reset never proves stable history for the caller's outer test callbacks.
#[test]
fn internal_reset_cannot_protect_outer_mock_observations() {
    let source = include_str!(
        "../../../../../fixtures/oracle/caller-lifecycle-complete/helper-scoped-reset.test.ts"
    );
    let corpus = diagnostic(source, ("scoped-runner.ts", HELPER));
    assert_eq!(corpus.tests.len(), 3);
    assert!(!corpus.exclusions().is_empty());
    assert!(corpus
        .tests
        .iter()
        .any(|case| case.exclusion == Some(Exclusion::RegisteredElsewhere)));
}
