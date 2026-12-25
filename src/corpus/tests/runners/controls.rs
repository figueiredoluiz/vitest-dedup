//! Owned positive runner counts, duplicate findings and report provenance.

use super::*;

const INERT_CALL_RUNNER: &str =
    include_str!("../../../../fixtures/oracle/closed-caller-inert-call/runner.ts");
const INERT_CALL_SUITE: &str =
    include_str!("../../../../fixtures/oracle/closed-caller-inert-call/suite.test.ts");

/// The same inert setup fact applies to expanded and handwritten comparisons.
#[test]
fn proved_inert_caller_calls_preserve_comparison_context() {
    for (source, comparable, duplicates) in [
        (
            include_str!("../../../../fixtures/oracle/closed-caller-inert-call/ordinary.test.ts"),
            4,
            3,
        ),
        (INERT_CALL_SUITE, 3, 1),
        (
            include_str!("../../../../fixtures/oracle/closed-caller-inert-call/local.test.ts"),
            2,
            1,
        ),
    ] {
        let corpus = corpora(
            &[("runner.ts", INERT_CALL_RUNNER), ("case.test.ts", source)],
            &["case.test.ts"],
        )
        .remove(0);
        assert_eq!(corpus.tests.len(), comparable, "{source}");
        assert!(corpus.exclusions().is_empty(), "{source}");
        let key = corpus
            .tests
            .iter()
            .find(|case| case.title.as_deref() != Some("different"))
            .unwrap()
            .key;
        for case in &corpus.tests {
            assert_eq!(
                case.key == key,
                case.title.as_deref() != Some("different"),
                "{source}"
            );
        }
        assert_eq!(
            duplicate_count("case.test.ts", corpus),
            duplicates,
            "{source}"
        );
    }
}

/// A call the shared proof refuses must keep the caller exclusion.
#[test]
fn effectful_caller_setup_stays_unproved() {
    let source =
        include_str!("../../../../fixtures/oracle/closed-caller-inert-call/effect.test.ts");
    let corpus = corpora(
        &[("runner.ts", INERT_CALL_RUNNER), ("case.test.ts", source)],
        &["case.test.ts"],
    )
    .remove(0);
    assert_eq!(corpus.tests.len(), 2);
    assert_eq!(
        corpus.exclusions(),
        std::collections::BTreeMap::from([
            (Exclusion::RegisteredElsewhere, 1),
            (Exclusion::UnprovedRunner, 1),
        ])
    );
    assert!(owned_findings("case.test.ts", corpus).findings.is_empty());
}

/// Module and suite calls spend one allowance before their batch may expand.
#[test]
fn inert_caller_calls_share_the_batch_work_budget() {
    let suite = "describe('closed caller'";
    let setup = "  prepare()\n";
    assert_eq!(INERT_CALL_SUITE.matches(suite).count(), 1);
    assert_eq!(INERT_CALL_SUITE.matches(setup).count(), 1);
    for (calls, excluded) in [(2, 0), (80, 3)] {
        let caller = INERT_CALL_SUITE
            .replace(suite, &format!("{}{suite}", "prepare()\n".repeat(calls)))
            .replace(setup, &setup.repeat(calls));
        let corpus = corpora(
            &[("runner.ts", INERT_CALL_RUNNER), ("case.test.ts", &caller)],
            &["case.test.ts"],
        )
        .remove(0);
        assert_eq!(corpus.tests.len(), 3);
        assert_eq!(corpus.exclusions().values().sum::<usize>(), excluded);
        assert_eq!(
            duplicate_count("case.test.ts", corpus),
            usize::from(excluded == 0)
        );
    }
}

/// Named and default callables become comparable; changing the actual behavior retains silence.
#[test]
fn permanent_runner_controls_preserve_execution_counts_and_findings() {
    for (runner, caller, expected) in [
        (
            include_str!("../../../../fixtures/recall/framework-runner-named-control/runner.ts"),
            include_str!(
                "../../../../fixtures/recall/framework-runner-named-control/slugs.test.ts"
            ),
            1,
        ),
        (
            include_str!("../../../../fixtures/recall/framework-runner-default-const/runner.ts"),
            include_str!(
                "../../../../fixtures/recall/framework-runner-default-const/slugs.test.ts"
            ),
            1,
        ),
        (
            include_str!(
                "../../../../fixtures/recall/framework-runner-default-const-negative/runner.ts"
            ),
            include_str!(
                "../../../../fixtures/recall/framework-runner-default-const-negative/slugs.test.ts"
            ),
            0,
        ),
    ] {
        assert_runner_control(runner, caller, expected);
    }
}

fn assert_runner_control(runner: &str, caller: &str, expected: usize) {
    let corpus = corpora(
        &[("runner.ts", runner), ("slugs.test.ts", caller)],
        &["slugs.test.ts"],
    )
    .remove(0);
    assert_eq!(corpus.tests.len(), 2);
    assert_eq!(
        corpus
            .tests
            .iter()
            .filter(|case| case.exclusion.is_none())
            .count(),
        2,
        "{corpus:?}"
    );
    assert_eq!(corpus.helper_sources.len(), 1);
    let claims: Vec<_> = findings(corpus)
        .into_iter()
        .filter(|finding| finding.rule == Rule::DuplicateTest)
        .collect();
    assert_eq!(claims.len(), expected, "{claims:?}");
    if let Some(finding) = claims.first() {
        assert_registration_provenance(finding);
    }
}

/// Runner expansion needs a directly inspectable suite callback, even for an empty suite.
#[test]
fn indirect_suite_callback_refuses_runner_expansion() {
    let runner =
        include_str!("../../../../fixtures/recall/framework-runner-named-control/runner.ts");
    let ordinary =
        include_str!("../../../../fixtures/recall/framework-runner-named-control/slugs.test.ts");
    let caller = format!(
        "import {{ describe }} from 'vitest'; function collect() {{}}
         describe('scope', collect);\n{ordinary}"
    );
    let inline = caller.replace("'scope', collect", "'scope', () => {}");
    assert_runner_control(runner, &inline, 1);

    let corpus = corpora(
        &[("runner.ts", runner), ("slugs.test.ts", &caller)],
        &["slugs.test.ts"],
    )
    .remove(0);
    assert_eq!(corpus.tests.len(), 2);
    assert_eq!(
        corpus.exclusions(),
        std::collections::BTreeMap::from([
            (Exclusion::RegisteredElsewhere, 1),
            (Exclusion::UnprovedRunner, 1),
        ])
    );
    assert!(corpus.helper_sources.is_empty());
    assert!(findings(corpus).is_empty());
}

/// The declaration stays in the helper and records the caller that invoked it.
fn assert_registration_provenance(finding: &crate::model::Finding) {
    assert!(finding
        .locations
        .iter()
        .any(|location| location.path == std::path::Path::new("runner.ts")));
    assert!(finding
        .locations
        .iter()
        .any(|location| location.path == std::path::Path::new("slugs.test.ts")));
    let helper = finding
        .locations
        .iter()
        .position(|location| location.path == std::path::Path::new("runner.ts"))
        .unwrap();
    assert_eq!(
        finding.registration_files[helper],
        [PathBuf::from("slugs.test.ts")]
    );
}

/// Returning a template is not an invocation: a failed batch emits no speculative helper records.
#[test]
fn a_failed_sibling_call_cannot_leave_partial_expansion_records() {
    let source =
        include_str!("../../../../fixtures/recall/framework-runner-named-control/runner.ts");
    let caller="import {defineSlugChecks} from './runner'; defineSlugChecks('page'); defineSlugChecks(unknown);";
    let corpus = corpora(
        &[("runner.ts", source), ("slugs.test.ts", caller)],
        &["slugs.test.ts"],
    )
    .remove(0);
    assert_eq!(corpus.tests.len(), 2);
    assert!(corpus.tests.iter().all(
        |case| case.origin.is_none() && case.exclusion == Some(Exclusion::RegisteredElsewhere)
    ));
    assert!(corpus.helper_sources.is_empty());
    assert!(findings(corpus).is_empty());
}

/// Repetition counts executions: two calls of one template are four runtime tests whose written
/// pair still pairs, and each invocation pairs with its own twin across calls (distinct
/// declarations, one per invocation).
#[test]
fn repeated_imported_calls_pair_per_invocation() {
    let runner = include_str!(
        "../../../../fixtures/recall/runner-repeated-registration-ownership/runner.ts"
    );
    let caller = include_str!(
        "../../../../fixtures/recall/runner-repeated-registration-ownership/run.test.ts"
    );
    let corpus = corpora(
        &[("runner.ts", runner), ("run.test.ts", caller)],
        &["run.test.ts"],
    )
    .remove(0);
    assert_eq!(corpus.tests.len(), 4);
    assert!(corpus.tests.iter().all(|case| case.exclusion.is_none()));
    assert_eq!(corpus.helper_sources.len(), 1);
    let findings = findings_in(corpus, "run.test.ts");
    // The written pair, and one duplicate per template test between the two invocations.
    assert_eq!(findings.len(), 5, "{findings:?}");
    let duplicates: Vec<_> = findings
        .iter()
        .filter(|finding| finding.rule == Rule::DuplicateTest)
        .collect();
    assert_eq!(duplicates.len(), 3);
    assert!(duplicates.iter().all(|finding| {
        finding.locations.len() == 2
            && finding
                .locations
                .iter()
                .all(|location| location.path == std::path::Path::new("runner.ts"))
    }));
    // Each invocation twin pairs with itself across calls: the titles agree within the pair.
    assert!(duplicates
        .iter()
        .any(|finding| finding.titles[0] == finding.titles[1]
            && finding.titles[0] == "runner normalizes first label"));
    assert!(duplicates
        .iter()
        .any(|finding| finding.titles[0] == finding.titles[1]
            && finding.titles[0] == "runner normalizes second label"));
    assert!(duplicates
        .iter()
        .any(|finding| finding.titles[0] != finding.titles[1]));
    assert_eq!(
        duplicates[0].registration_files,
        vec![vec![PathBuf::from("run.test.ts")]; 2]
    );
}

/// Source identity distinguishes same-offset declarations in different helper modules.
#[test]
fn equal_offsets_in_distinct_helpers_preserve_the_owned_duplicate() {
    let corpus = corpora(
        &[
            (
                "left.ts",
                include_str!(
                    "../../../../fixtures/recall/runner-declaration-origin-collision/left.ts"
                ),
            ),
            (
                "right.ts",
                include_str!(
                    "../../../../fixtures/recall/runner-declaration-origin-collision/right.ts"
                ),
            ),
            (
                "run.test.ts",
                include_str!(
                    "../../../../fixtures/recall/runner-declaration-origin-collision/run.test.ts"
                ),
            ),
        ],
        &["run.test.ts"],
    )
    .remove(0);
    assert_eq!(corpus.tests.len(), 2);
    assert!(corpus.tests.iter().all(|case| case.exclusion.is_none()));
    assert_eq!(corpus.tests[0].span, corpus.tests[1].span);
    let findings = findings_in(corpus, "run.test.ts");
    assert_eq!(findings.len(), 2, "{findings:?}");
    assert!(findings
        .iter()
        .any(|finding| finding.rule == Rule::DuplicateTest));
    assert!(findings
        .iter()
        .any(|finding| finding.rule == Rule::DuplicateTestName));
    for finding in findings {
        assert_eq!(finding.locations.len(), 2);
        assert_ne!(finding.locations[0].path, finding.locations[1].path);
    }
}
