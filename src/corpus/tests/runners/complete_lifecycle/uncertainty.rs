//! Unproved lifecycle and first-observation routes keep explicit uncertainty.

use super::*;

const REFUSED: &[(&str, usize)] = &[
    (
        include_str!(
            "../../../../../fixtures/oracle/caller-lifecycle-complete/test-local-mock-unknown-hook.test.ts"
        ),
        2,
    ),
    (
        include_str!(
            "../../../../../fixtures/oracle/caller-lifecycle-complete/named-helper-hook.test.ts"
        ),
        4,
    ),
    (
        include_str!(
            "../../../../../fixtures/oracle/caller-lifecycle-complete/mock-registry-return.test.ts"
        ),
        3,
    ),
    (
        include_str!(
            "../../../../../fixtures/oracle/caller-lifecycle-complete/local-mock-async.test.ts"
        ),
        4,
    ),
    (
        include_str!("../../../../../fixtures/oracle/caller-lifecycle-complete/uncertain.test.ts"),
        2,
    ),
    (
        include_str!(
            "../../../../../fixtures/oracle/caller-lifecycle-complete/uncertain-around.test.ts"
        ),
        2,
    ),
    (
        include_str!(
            "../../../../../fixtures/oracle/caller-lifecycle-complete/shadowed-mock.test.ts"
        ),
        2,
    ),
    (
        include_str!(
            "../../../../../fixtures/oracle/caller-lifecycle-complete/around-suffix-first.test.ts"
        ),
        3,
    ),
    (
        include_str!(
            "../../../../../fixtures/oracle/caller-lifecycle-complete/mock-global-restore.test.ts"
        ),
        3,
    ),
    (
        include_str!(
            "../../../../../fixtures/oracle/caller-lifecycle-complete/mock-unprotected.test.ts"
        ),
        3,
    ),
    (
        include_str!(
            "../../../../../fixtures/oracle/caller-lifecycle-complete/mock-escaped.test.ts"
        ),
        2,
    ),
];

/// Refusal is atomic: a known effect must not leak partially expanded helper participants.
#[test]
fn unproved_lifecycle_retains_batch_uncertainty() {
    for &(source, count) in REFUSED {
        let corpus = caller(source);
        assert_eq!(corpus.tests.len(), count, "{source}");
        assert!(!corpus.exclusions().is_empty(), "{source}");
        assert!(
            corpus
                .tests
                .iter()
                .any(|case| case.exclusion == Some(Exclusion::RegisteredElsewhere)),
            "{source}"
        );
    }
}

/// Teardown completion does not prove the first value equals later observations.
#[test]
fn teardown_keeps_changing_first_observation_ineligible() {
    let source = include_str!(
        "../../../../../fixtures/oracle/caller-lifecycle-complete/after-each-first.test.ts"
    );
    let corpus = caller(source);
    assert_eq!(corpus.tests.len(), 4);
    assert_eq!(
        corpus
            .tests
            .iter()
            .filter(|case| case.exclusion == Some(Exclusion::OrderDependentState))
            .count(),
        2
    );
    assert_eq!(
        corpus
            .tests
            .iter()
            .filter(|case| case.exclusion.is_none())
            .count(),
        2
    );
    assert_eq!(duplicate_count("case.test.ts", corpus), 1);
}
