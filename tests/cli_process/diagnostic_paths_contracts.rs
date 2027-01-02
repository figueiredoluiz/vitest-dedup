//! diagnostic paths contracts for the process-level CLI contracts.
use super::*;

/// Regression fixture for CLI reporting: a wholly excluded file is named on stderr and
/// counted in the report.
#[test]
fn a_wholly_excluded_file_is_named_on_stderr_and_counted_in_the_report() {
    // The deception this closes: `blind.test.ts` produces no findings, so it appears nowhere
    // in any reporter's output. Without this diagnostic, a reader cannot tell it apart from a
    // file that was compared and came back clean -- and the corpus-wide count cannot help,
    // because it says how MANY tests were excluded, never that they were all of one file.
    //
    // `vi.doMock` is not hoisted, so it taints every test in the file (extract.rs F4): both
    // tests here get an unresolved context, which makes the whole file blind.
    let directory = tempfile::tempdir().unwrap();
    //
    // A file's tests are left out when a wrapper call registers what the file does not
    // spell, which a self-calling helper does.
    let blind = {
        std::fs::write(
            directory.path().join("rec.ts"),
            "import { test, expect } from 'vitest';\n\
                 export function run() { run(); test('x', () => { expect(1).toBe(1); }); }\n",
        )
        .unwrap();
        "import { run } from './rec';\nrun();\n"
    };
    std::fs::write(directory.path().join("blind.test.ts"), blind).unwrap();
    std::fs::write(
        directory.path().join("seen.test.ts"),
        r#"
                import { test, expect } from 'vitest';
                test('c', () => { expect(3).toBe(3); });
            "#,
    )
    .unwrap();

    let (stderr, report) = run_json_with_stderr(directory.path(), ExitCode::Success);
    assert!(
        stderr.contains("blind.test.ts"),
        "a file whose every test was excluded must be NAMED, not merely counted: {stderr}"
    );
    assert!(
        !stderr.contains("seen.test.ts"),
        "a file that was actually compared must not be listed as blind: {stderr}"
    );

    assert_eq!(
        report["blindFiles"], 1,
        "the machine contract must carry the count a gate can act on: {report:#?}"
    );
}

/// R26 (S12): stderr diagnostic paths are relativized against the analysis root, like every
/// `locations[].path` in every report already is. Before the fix, one site was relativized
/// and its sibling was not: both input routes must preserve the same contract.
#[test]
fn stderr_diagnostic_paths_are_relativized_against_the_analysis_root() {
    let dir = tempfile::tempdir().unwrap();
    write_broken_parse_file(dir.path());
    let stderr = run_stderr(dir.path(), ExitCode::OperationalError);
    assert!(
        stderr.contains("src/broken.test.ts"),
        "the diagnostic names its file relative to the root: {stderr}"
    );
    assert!(
        !stderr.contains(dir.path().display().to_string().as_str()),
        "the absolute analysis root must not appear: {stderr}"
    );
}

/// R27: the sweep form of R26 -- the property holds over EVERY stderr line, not only the one
/// site the fix touches. A fix applied to the reported list but not the "could not be fully
/// analyzed" banner (or the reverse) passes R26 and fails here. The one deliberate
/// exception is discovery's traversal-error line, which names the analysis root the caller
/// passed: relativized it would read as a bare `.`, saying nothing.
#[test]
fn no_stderr_line_contains_the_analysis_root_prefix() {
    let dir = diagnostic_sweep_project();

    let stderr = run_stderr(dir.path(), ExitCode::Success);
    let root = dir.path().display().to_string().replace('\\', "/");
    let offenders: Vec<&str> = stderr
        .lines()
        .filter(|line| line.replace('\\', "/").contains(root.as_str()))
        .collect();
    assert!(
        offenders.is_empty(),
        "every stderr line must be free of the absolute analysis root: {offenders:?}"
    );

    // A work-performed floor on the sweep itself. Without it, a fixture that stopped
    // producing diagnostics -- a config this scan learns to read, a shape that stops being
    // degraded -- would leave the assertion above true over almost no lines and still green.
    // These are the four shapes the fixture exists to reach.
    // A parse failure's detail, and the helper chain past the depth limit, whose tests are
    // excluded as `registered-elsewhere` rather than printing a diagnostic.
    let (parse_failure, deep_helper) = ("could not be parsed", "registered-elsewhere");
    for expected in [
        "the Vitest project map is incomplete",
        "could not be fully analyzed",
        "no comparable test bodies in",
        parse_failure,
        "exceeds the",
        "includeSource",
        deep_helper,
    ] {
        assert!(
            stderr.contains(expected),
            "the fixture no longer reaches the `{expected}` path, so this sweep is not \
                 sweeping it: {stderr}"
        );
    }
}
