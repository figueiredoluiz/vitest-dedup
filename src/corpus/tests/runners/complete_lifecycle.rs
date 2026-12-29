//! Complete effective caller lifecycle on the owned runtime sources.

use super::*;

mod budgets;
mod contexts;
mod diagnostics;
mod nesting;
mod review_regressions;
mod scoped;
mod uncertainty;

const RUNNER: &str =
    include_str!("../../../../fixtures/oracle/caller-lifecycle-complete/runner.ts");

/// Read the same caller and helper text used by the runtime oracle.
fn caller(source: &str) -> FileCorpus {
    let mut results = corpora(
        &[("runner.ts", RUNNER), ("case.test.ts", source)],
        &["case.test.ts"],
    );
    assert_eq!(results.len(), 1);
    results.remove(0)
}

/// Diagnostic and ordinary keys read one owned caller/helper snapshot under the same settings.
fn diagnostic(source: &str, helper: (&str, &str)) -> FileCorpus {
    snapshot(
        source,
        helper,
        Run {
            diagnostics: true,
            ..Default::default()
        },
    )
    .1
}

/// Keep source and settings identical when comparing diagnostic and binding-work modes.
fn snapshot(source: &str, helper: (&str, &str), mut run: Run) -> (Run, FileCorpus) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(helper.0), helper.1).unwrap();
    fs::write(dir.path().join("case.test.ts"), source).unwrap();
    let path = dir.path().join("case.test.ts");
    let parsed = crate::lang::parse(&path, source).unwrap();
    let corpus = crate::corpus::read_parsed(
        crate::corpus::runners::Module {
            path: &path,
            source,
            parsed: &parsed,
        },
        Setting::vitest5(dir.path()),
        &mut run,
        None,
    )
    .unwrap();
    (run, corpus)
}

const ADMITTED: &[(&str, usize)] = &[
    (
        include_str!(
            "../../../../fixtures/oracle/caller-lifecycle-complete/mock-after-return.test.ts"
        ),
        4,
    ),
    (
        include_str!("../../../../fixtures/oracle/caller-lifecycle-complete/local-mock.test.ts"),
        3,
    ),
    (
        include_str!("../../../../fixtures/oracle/caller-lifecycle-complete/suite.test.ts"),
        3,
    ),
    (
        include_str!("../../../../fixtures/oracle/caller-lifecycle-complete/siblings.test.ts"),
        6,
    ),
    (
        include_str!("../../../../fixtures/oracle/caller-lifecycle-complete/helper-suite.test.ts"),
        5,
    ),
    (
        include_str!("../../../../fixtures/oracle/caller-lifecycle-complete/local-helper.test.ts"),
        3,
    ),
    (
        include_str!("../../../../fixtures/oracle/caller-lifecycle-complete/after-each.test.ts"),
        3,
    ),
    (
        include_str!("../../../../fixtures/oracle/caller-lifecycle-complete/after-all.test.ts"),
        3,
    ),
    (
        include_str!("../../../../fixtures/oracle/caller-lifecycle-complete/around-each.test.ts"),
        3,
    ),
    (
        include_str!("../../../../fixtures/oracle/caller-lifecycle-complete/around-all.test.ts"),
        3,
    ),
    (
        include_str!("../../../../fixtures/oracle/caller-lifecycle-complete/mock-before.test.ts"),
        4,
    ),
    (
        include_str!("../../../../fixtures/oracle/caller-lifecycle-complete/mock-after.test.ts"),
        4,
    ),
    (
        include_str!("../../../../fixtures/oracle/caller-lifecycle-complete/mock-instance.test.ts"),
        4,
    ),
    (
        include_str!("../../../../fixtures/oracle/caller-lifecycle-complete/nested.test.ts"),
        3,
    ),
    (
        include_str!("../../../../fixtures/oracle/caller-lifecycle-complete/returned.test.ts"),
        3,
    ),
    (
        include_str!(
            "../../../../fixtures/oracle/caller-lifecycle-complete/local-returned.test.ts"
        ),
        3,
    ),
    (
        include_str!("../../../../fixtures/oracle/caller-lifecycle-complete/cleanup.test.ts"),
        3,
    ),
    (
        include_str!(
            "../../../../fixtures/oracle/caller-lifecycle-complete/mock-instance-restore.test.ts"
        ),
        4,
    ),
    (
        include_str!(
            "../../../../fixtures/oracle/caller-lifecycle-complete/around-suffix-restored.test.ts"
        ),
        4,
    ),
    (
        include_str!(
            "../../../../fixtures/oracle/caller-lifecycle-complete/implicit-cleanup.test.ts"
        ),
        3,
    ),
    (
        include_str!("../../../../fixtures/oracle/caller-lifecycle-complete/all-cleanup.test.ts"),
        3,
    ),
    (
        include_str!("../../../../fixtures/oracle/caller-lifecycle-complete/mock-metadata.test.ts"),
        4,
    ),
];

/// Every supported lifecycle keeps its helper participants and a real duplicate control.
#[test]
fn completed_lifecycle_retains_owned_participants() {
    for &(source, count) in ADMITTED {
        let corpus = caller(source);
        assert_eq!(corpus.tests.len(), count, "{source}");
        assert!(
            corpus.exclusions().is_empty(),
            "{source}: {:?}",
            corpus.exclusions()
        );
        let findings = owned_findings("case.test.ts", corpus);
        assert!(
            findings
                .findings
                .iter()
                .any(|finding| finding.rule == Rule::DuplicateTest),
            "{source}"
        );
    }
}
