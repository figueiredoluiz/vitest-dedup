//! command support for the process-level CLI contracts.
use super::*;

/// Runs the analyzer over `files` and returns the exit code and stderr.
pub(super) fn run_files(files: &[(&str, &str)]) -> (Option<i32>, String) {
    let directory = tempfile::tempdir().unwrap();
    for (name, contents) in files {
        let path = directory.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, contents).unwrap();
    }
    let output = assert_cmd::Command::cargo_bin("vitest-dedup")
        .unwrap()
        .arg(directory.path())
        .args(["--reporters", "json", "--no-metrics", "--output"])
        .arg(directory.path().join("report"))
        .output()
        .unwrap();
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

pub(super) const EMPTY_TABLE: &str = "import { test, expect } from 'vitest';\n\
        test.each([])('never %s', (v) => { expect(v).toBe(1); });\n";

/// The `--fail-on-incomplete` re-run the unresolved-globals tests end with: the same
/// repository, reported to a throwaway prefix, must fail with `OperationalError` -- not the
/// duplicate-test exit and not a crash.
pub(super) fn assert_fail_on_incomplete_is_operational_error(root: &std::path::Path) {
    assert_cmd::Command::cargo_bin("vitest-dedup")
        .unwrap()
        .arg(root)
        .args(["--reporters", "json", "--output"])
        .arg(root.join("report2"))
        .arg("--fail-on-incomplete")
        .assert()
        .failure()
        .code(ExitCode::OperationalError.code());
}

/// Run the CLI successfully with a JSON output prefix, then read and parse the generated
/// report.
pub(super) fn run_json(root: &std::path::Path, extra_args: &[&str]) -> serde_json::Value {
    let output_prefix = root.join("report");
    // The process outcome is part of what this helper verifies, not just the file it leaves
    // behind: a non-zero exit here would mean the report below is stale (or missing), and the
    // downstream assertions on it would either fail confusingly or -- worse -- pass against
    // leftover state from an earlier run.
    assert_cmd::Command::cargo_bin("vitest-dedup")
        .unwrap()
        .arg(root)
        .args(["--reporters", "json", "--output"])
        .arg(&output_prefix)
        .args(extra_args)
        .assert()
        .success();
    let report = std::fs::read_to_string(root.join("report.json")).unwrap_or_else(|error| {
        panic!(
            "expected {}.json to be written: {error}",
            output_prefix.display()
        )
    });
    serde_json::from_str(&report).unwrap()
}

/// Runs the binary and returns `(exit code, stdout, stderr)`.
pub(super) fn run_cli(root: &std::path::Path, args: &[&str]) -> (Option<i32>, String, String) {
    let output = assert_cmd::Command::cargo_bin("vitest-dedup")
        .expect("binary")
        .arg(root)
        .args(args)
        .output()
        .expect("run");
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// Read and parse the JSON file for an output prefix, panicking with path context on
/// failure.
pub(super) fn read_json_report(prefix: &std::path::Path) -> serde_json::Value {
    let path = prefix.with_extension("json");
    serde_json::from_str(
        &std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("reading {}: {error}", path.display())),
    )
    .expect("the JSON reporter emits valid JSON")
}

// =========================================================================================
// Type-level tests, end to end through the real binary.
//
// A type-level suite's whole content is its type arguments. When those were erased from the
// body fingerprint, `expectTypeOf`/`assertType`/hand-rolled `assertEqual<A, B>` suites read
// as a file full of byte-identical tests and failed other people's builds at Error severity.
// The three rules below are asserted separately because they key on different things:
// `duplicate-test` on `alpha`, `near-duplicate-test` and `subsumed-test` on behavior events.
// =========================================================================================

/// Every rule enabled, including `subsumed-test`, the one rule that is off by default, so a
/// run that reports nothing has actually been asked the question by all three.
pub(super) fn run_all_rules(root: &std::path::Path, prefix: &std::path::Path) -> serde_json::Value {
    run_cli(
        root,
        &[
            "--rule",
            "subsumed-test=warning",
            "--reporters",
            "json",
            "--output",
            prefix.to_str().unwrap(),
        ],
    );
    read_json_report(prefix)
}

/// Create and return a temporary workspace containing the requested source file.
pub(super) fn single_file_project(file: &str, contents: &str) -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join(file), contents).unwrap();
    directory
}

/// Run the fixture CLI and parse each stdout line as an independent JSON record.
pub(super) fn run_jsonl(root: &std::path::Path, extra_args: &[&str]) -> Vec<serde_json::Value> {
    let (_, stdout, _) = run_cli(root, extra_args);
    stdout
        .lines()
        .map(|line| {
            serde_json::from_str(line)
                .unwrap_or_else(|error| panic!("not standalone JSON: {error}\n{line}"))
        })
        .collect()
}

/// A `beforeEach` and an `afterEach` with byte-identical bodies.
pub(super) const BEFORE_EACH_AND_AFTER_EACH_WITH_IDENTICAL_BODIES: &str = r#"
        import { describe, test, beforeEach, afterEach, expect } from 'vitest';

        describe('reporting', () => {
            beforeEach(() => {
                resetState();
            });

            afterEach(() => {
                resetState();
            });

            test('does the thing', () => {
                expect(1).toBe(1);
            });
        });
    "#;
