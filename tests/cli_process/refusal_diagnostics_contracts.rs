//! refusal diagnostics contracts for the process-level CLI contracts.
use super::*;

/// A file read only in part is listed under the diagnostics beside its root-relative path; a
/// clean file is not.
#[test]
fn the_analyzer_lists_a_partly_read_file_among_the_diagnostics() {
    let (_, stderr) = run_files(&[
        ("src/broken.test.ts", "test(: broken {\n"),
        (
            "src/clean.test.ts",
            "import { test, expect } from 'vitest';\ntest('c', () => { expect(1).toBe(1); });\n",
        ),
    ]);
    assert!(stderr.contains("could not be fully analyzed"), "{stderr}");
    assert!(stderr.contains("src/broken.test.ts: "), "{stderr}");
    assert!(!stderr.contains("src/clean.test.ts"), "{stderr}");
}

/// Regression fixture for CLI reporting: ordinary zero extraction names observation and
/// both binding sources.
#[test]
fn ordinary_zero_extraction_names_observation_and_both_binding_sources() {
    // Contrast with the test above: zero extraction gives no static proof of WHY no test was
    // declared. It may be a project-level globals setting, a build transform may inject the
    // import only at runtime, or a supported binding may simply be unused. The hint must
    // state the observation and preserve both remedies instead of promoting a cause.
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(
        directory.path().join("ambient.test.ts"),
        r#"
                test('ambient, never recognized without globals', () => {
                    expect(1).toBe(1);
                });
            "#,
    )
    .unwrap();
    let (stderr, report) = run_json_with_stderr(directory.path(), ExitCode::OperationalError);
    assert!(
        stderr.contains("The analyzer extracted no tests"),
        "the hint must say what static analysis actually observed: {stderr}"
    );
    assert!(
        stderr.contains("--globals") && stderr.contains("unplugin-auto-import"),
        "the hint must name both supported binding sources to investigate: {stderr}"
    );
    assert!(
        !stderr.contains("The usual cause is"),
        "the hint must not claim an unobserved cause is usual: {stderr}"
    );
    assert!(
        !stderr.contains("No test suite found in file"),
        "the empty-table explanation must not appear when nothing was proven empty: {stderr}"
    );

    assert_eq!(report["testsAnalyzed"], 0, "{report:#?}");
    assert_eq!(report["incomplete"], true, "{report:#?}");
}

/// A refusal must not hide an unexcluded file's binding hint or ordinary findings.
#[test]
fn zero_extraction_with_mixed_refusals_keeps_binding_advice_and_positives() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(
        directory.path().join("broken.test.ts"),
        "import { test } from 'vitest';\nconst = ;\n",
    )
    .unwrap();
    let ordinary = directory.path().join("ordinary.test.ts");
    std::fs::write(
        &ordinary,
        "test('ambient', () => { expect(1).toBe(1); });\n",
    )
    .unwrap();
    let (stderr, report) = run_json_with_stderr(directory.path(), ExitCode::OperationalError);
    assert_eq!(report["testsAnalyzed"], 0, "{report:#?}");
    assert_eq!(report["filesAnalyzed"], 2, "{report:#?}");
    assert_eq!(report["excludedFiles"].as_array().unwrap().len(), 1);
    assert!(stderr.contains("--globals"), "{stderr}");
    assert!(stderr.contains("unplugin-auto-import"), "{stderr}");
    assert!(!stderr.contains("recorded analysis exclusions"), "{stderr}");

    std::fs::write(
        &ordinary,
        "import { test, expect } from 'vitest';\n\
             test('one',()=>expect(1).toBe(1));\n\
             test('two',()=>expect(1).toBe(1));\n",
    )
    .unwrap();
    let (_, report) = run_json_with_stderr(directory.path(), ExitCode::QualityGateFailed);
    assert_eq!(report["testsAnalyzed"], 2, "{report:#?}");
    assert_eq!(report["findings"].as_array().unwrap().len(), 1);
    assert_eq!(report["findings"][0]["rule"], "duplicate-test");
    assert_eq!(report["incomplete"], true, "{report:#?}");
    assert_eq!(report["excludedFiles"].as_array().unwrap().len(), 1);
}
