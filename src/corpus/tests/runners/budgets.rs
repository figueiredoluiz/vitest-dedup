//! Caller work and source-read budgets for ordinary helper invocation.

use super::*;

/// Repeated proofs fit, while distinct exports exhaust the aggregate parse allowance.
#[test]
fn imported_runner_proofs_bound_repeated_source_reads() {
    let results = corpora(
        &[
            (
                "helper.ts",
                include_str!("../../../../fixtures/oracle/helper-proof-work/helper.ts"),
            ),
            (
                "repeated.ts",
                include_str!("../../../../fixtures/oracle/helper-proof-work/repeated.ts"),
            ),
            (
                "large.test.ts",
                include_str!("../../../../fixtures/oracle/helper-proof-work/large.test.ts"),
            ),
            (
                "control.test.ts",
                include_str!("../../../../fixtures/oracle/helper-proof-work/control.test.ts"),
            ),
            (
                "repeated.test.ts",
                include_str!("../../../../fixtures/oracle/helper-proof-work/repeated.test.ts"),
            ),
        ],
        &["large.test.ts", "control.test.ts", "repeated.test.ts"],
    );
    assert_eq!(
        results
            .iter()
            .map(|result| result.tests.len())
            .collect::<Vec<_>>(),
        [16, 2, 128]
    );
    assert_all_wrappers_refused(&results[..1]);
    assert_rule_absent(
        owned_findings("large.test.ts", results[0].clone()),
        Rule::DuplicateTest,
    );
    assert!(results[1..]
        .iter()
        .flat_map(|result| &result.tests)
        .all(|case| case.exclusion.is_none()));
    assert_eq!(duplicate_count("control.test.ts", results[1].clone()), 1);
    assert_ne!(results[2].tests[0].key, results[2].tests[127].key);
}

/// Repeated calls retain distinct argument identities without billing the entire caller each time.
#[test]
fn repeated_cheap_calls_fit_the_caller_work_budget() {
    let results = corpora(
        &[
            (
                "cheap.ts",
                include_str!("../../../../fixtures/oracle/runner-call-work/cheap.ts"),
            ),
            (
                "many.test.ts",
                include_str!("../../../../fixtures/oracle/runner-call-work/many.test.ts"),
            ),
        ],
        &["many.test.ts"],
    );
    let cases = &results[0].tests;
    assert_eq!(cases.len(), 1999);
    assert!(cases.iter().all(|case| case.exclusion.is_none()));
    assert_ne!(cases[0].key, cases[1998].key);
}
