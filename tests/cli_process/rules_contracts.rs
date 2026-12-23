//! rules contracts for the process-level CLI contracts.
use super::*;

/// A copied block fails the gate its tests fail written out: the owned copy exits 1, where
/// reporting it as one Warning suite finding once let it pass.
#[test]
fn a_copied_block_fails_the_gate() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(
        directory.path().join("cases.test.ts"),
        include_str!("../../fixtures/oracle/duplicate-suites/cases.test.ts"),
    )
    .unwrap();
    let output = assert_cmd::Command::cargo_bin("vitest-dedup")
        .unwrap()
        .arg(directory.path())
        .args(["--reporters", "jsonl"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let suite: serde_json::Value = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .find(|record| record["rule"] == "duplicate-suite")
        .expect("the copy is reported as a suite");
    assert_eq!(suite["severity"], "warning");
    assert_eq!(suite["covers"]["severity"], "error");
    assert_eq!(suite["covers"]["locations"].as_array().unwrap().len(), 4);
}

/// The rule preserves its consolidation verdict through the CLI and JSONL.
#[test]
fn parameterization_reports_cases_to_keep() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(
        directory.path().join("cases.test.ts"),
        include_str!("../../fixtures/duplicates/parameterization-contract.test.ts"),
    )
    .unwrap();
    let output = assert_cmd::Command::cargo_bin("vitest-dedup")
        .unwrap()
        .arg(directory.path())
        .args([
            "--reporters",
            "jsonl",
            "--rule",
            "parameterization-candidate=error",
            "--rule",
            "duplicate-test=off",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let records: Vec<serde_json::Value> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let summary = records.iter().find(|r| r["type"] == "summary").unwrap();
    assert_eq!(summary["testsAnalyzed"], 10);
    assert_eq!(summary["unresolvedTests"], 0);
    assert_eq!(summary["errors"], 2);
    let findings: Vec<_> = records.iter().filter(|r| r["type"] == "finding").collect();
    assert_eq!(findings.len(), 2);
    for finding in findings {
        assert_eq!(finding["rule"], "parameterization-candidate");
        assert_eq!(finding["severity"], "error");
        assert_eq!(finding["verdict"], "consolidatable");
        assert!(finding["message"]
            .as_str()
            .unwrap()
            .contains("keeps every case as its own row"));
    }
}

/// The reproduction: two type-level assertions differing only in the type they assert about.
/// This was one `duplicate-test` at Error severity, `incomplete: false`, on correct code.
#[test]
fn type_level_tests_differing_only_in_type_arguments_are_not_duplicates() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::write(
        root.join("types.test.ts"),
        r#"
            import { test } from 'vitest';
            import { assertEqual } from './helpers';

            type Expected = Record<string, unknown>;

            test('checks a string mapping', () => {
                assertEqual<Record<string, string>, Expected>(true);
            });

            test('checks a number mapping', () => {
                assertEqual<Record<string, number>, Expected>(true);
            });
            "#,
    )
    .unwrap();

    let prefix = root.join("report");
    let report = run_all_rules(root, &prefix);
    assert_eq!(
        report["findings"].as_array().unwrap().len(),
        0,
        "two assertions about different types are not duplicates: {report:#?}"
    );
}

/// The same shape under `near-duplicate-test`, which keys on the sorted behavior multiset
/// rather than on `alpha`: reordering the setup call makes the two bodies' `alpha` differ, so
/// only the behavior events stand between these two tests and a finding.
#[test]
fn reordered_type_level_tests_are_not_near_duplicates() {
    let report = type_level_report(
        ", prepare",
        r#"
            test('checks a string mapping', () => {
                prepare();
                assertEqual<Record<string, string>, Expected>(true);
            });

            test('checks a number mapping', () => {
                assertEqual<Record<string, number>, Expected>(true);
                prepare();
            });
            "#,
    );
    assert_eq!(
        report["findings"].as_array().unwrap().len(),
        0,
        "the two bodies run different assertions, so their behavior events must differ: \
             {report:#?}"
    );
}

/// The same shape under `subsumed-test` (off by default, enabled here), which asks whether one
/// body's behavior events are a strict ordered subsequence of the other's. With the type
/// arguments erased, the shorter test's events were exactly a prefix of the longer one's.
#[test]
fn a_shorter_type_level_test_does_not_subsume_a_longer_one() {
    let report = type_level_report(
        ", prepare, cleanup",
        r#"
            test('checks a string mapping', () => {
                prepare();
                assertEqual<Record<string, string>, Expected>(true);
            });

            test('checks a number mapping and tidies up', () => {
                prepare();
                assertEqual<Record<string, number>, Expected>(true);
                cleanup();
            });
            "#,
    );
    assert_eq!(
        report["findings"].as_array().unwrap().len(),
        0,
        "an assertion about `string` is not contained in one about `number`: {report:#?}"
    );
}

/// The control that keeps the fix honest: two type-level tests that really are identical, type
/// arguments included, are still reported. A fix that silenced the false positive by making
/// every generic call distinct would pass the three tests above and fail this one.
#[test]
fn identical_type_level_tests_are_still_reported_as_duplicates() {
    let report = type_level_report(
        "",
        &[
            STRING_MAPPING_TEST,
            r#"

            test('checks a string mapping, again', () => {
                assertEqual<Record<string, string>, Expected>(true);
            });
            "#,
        ]
        .concat(),
    );
    let findings = report["findings"].as_array().unwrap();
    assert_eq!(findings.len(), 1, "{report:#?}");
    assert_eq!(findings[0]["rule"], "duplicate-test");
}

/// Whitespace inside a type argument is formatting, not content: a prettier run that respaced
/// `Record<string, string>` must not hide a real duplicate.
#[test]
fn type_arguments_differing_only_in_whitespace_are_still_duplicates() {
    let report = type_level_report(
        "",
        &[
            STRING_MAPPING_TEST,
            r#"

            test('checks a string mapping, again', () => {
                assertEqual<
                    Record< string , string >,
                    Expected
                >(true);
            });
            "#,
        ]
        .concat(),
    );
    let findings = report["findings"].as_array().unwrap();
    assert_eq!(
        findings.len(),
        1,
        "the two type arguments name the same type: {report:#?}"
    );
    assert_eq!(findings[0]["rule"], "duplicate-test");
}
