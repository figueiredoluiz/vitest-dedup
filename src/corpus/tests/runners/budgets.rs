//! Caller work and source-read budgets for imported helper invocation.

use super::*;

const FACTORY_BUDGET_FILES: &[(&str, &str)] = &[
    (
        "helper.ts",
        include_str!("../../../../fixtures/oracle/helper-proof-work/helper.ts"),
    ),
    (
        "factory-large.test.ts",
        include_str!("../../../../fixtures/oracle/helper-proof-work/factory-large.test.ts"),
    ),
    (
        "factory-repeated-large.test.ts",
        include_str!(
            "../../../../fixtures/oracle/helper-proof-work/factory-repeated-large.test.ts"
        ),
    ),
    (
        "factory-control.ts",
        include_str!("../../../../fixtures/oracle/helper-proof-work/factory-control.ts"),
    ),
    (
        "factory-control.test.ts",
        include_str!("../../../../fixtures/oracle/helper-proof-work/factory-control.test.ts"),
    ),
];

/// The inventory's second read must fit alongside the callable reader's first read.
#[test]
fn imported_callable_budgets_include_inventory_dependencies() {
    const DEPENDENCY: &str =
        include_str!("../../../../fixtures/oracle/inventory-dependency-work/dependency.ts");
    const HELPER: &str =
        include_str!("../../../../fixtures/oracle/inventory-dependency-work/helper.ts");
    const ORDINARY: &str =
        include_str!("../../../../fixtures/oracle/inventory-dependency-work/ordinary.test.ts");
    const FACTORY: &str =
        include_str!("../../../../fixtures/oracle/inventory-dependency-work/factory.test.ts");
    let large = format!("{DEPENDENCY}/*{}*/", "x".repeat(5 * 1024 * 1024));
    let paths = ["ordinary.test.ts", "factory.test.ts"];
    for (dependency, accepted) in [(DEPENDENCY, true), (large.as_str(), false)] {
        let corpora = corpora(
            &[
                ("dependency.ts", dependency),
                ("helper.ts", HELPER),
                (paths[0], ORDINARY),
                (paths[1], FACTORY),
            ],
            &paths,
        );
        for (path, corpus) in paths.into_iter().zip(corpora) {
            let expected_count = if accepted || path == paths[0] { 2 } else { 4 };
            assert_eq!(corpus.tests.len(), expected_count, "{path}");
            if accepted {
                assert!(corpus.tests.iter().all(|case| case.exclusion.is_none()));
                assert_eq!(duplicate_count(path, corpus), 1);
            } else {
                for case in &corpus.tests {
                    assert_eq!(
                        case.exclusion,
                        Some(Exclusion::RegisteredElsewhere),
                        "{path}"
                    );
                }
                assert_rule_absent(owned_findings(path, corpus), Rule::DuplicateTest);
            }
        }
    }
}

/// Distinct large factory proofs spend a shared allowance and repeated proofs retain each call.
#[test]
fn imported_factory_proofs_bound_repeated_source_reads() {
    let results = corpora(
        FACTORY_BUDGET_FILES,
        &[
            "factory-large.test.ts",
            "factory-repeated-large.test.ts",
            "factory-control.test.ts",
        ],
    );
    assert_eq!(
        results
            .iter()
            .map(|result| result.tests.len())
            .collect::<Vec<_>>(),
        [32, 9, 2]
    );
    assert_all_wrappers_refused(&results[..1]);
    assert_rule_absent(
        owned_findings("factory-large.test.ts", results[0].clone()),
        Rule::DuplicateTest,
    );
    assert!(results[1..]
        .iter()
        .flat_map(|result| &result.tests)
        .all(|case| case.exclusion.is_none()));
    let distinct: std::collections::HashSet<_> =
        results[1].tests.iter().map(|case| &case.key).collect();
    assert_eq!(distinct.len(), 9);
    assert_eq!(
        duplicate_count("factory-control.test.ts", results[2].clone()),
        1
    );
}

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
