//! command contracts for the process-level CLI contracts.
use super::*;

/// `--help` and `--version` are successful output, not failures.
///
/// clap models both as `Err`, so they used to reach `main`'s error handler: printed to stderr
/// and exited 2, the code this tool reserves for "the analyzer broke". A shell, a CI step, or
/// a release smoke test reading `--version` would all have seen a failure. Asserted on the
/// real process, because the bug was entirely in how the error was routed to the streams.
#[test]
fn help_and_version_succeed_on_stdout() {
    for flag in ["--help", "--version"] {
        let output = assert_cmd::Command::cargo_bin("vitest-dedup")
            .expect("binary")
            .arg(flag)
            .output()
            .expect("run");
        assert!(
            output.status.success(),
            "{flag} exited {:?}",
            output.status.code()
        );
        assert!(!output.stdout.is_empty(), "{flag} wrote nothing to stdout");
        assert!(
            output.stderr.is_empty(),
            "{flag} wrote to stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

/// The other half of the contract: a genuine argv error must still be an operational error on
/// stderr, so intercepting help/version did not turn every parse failure into a success.
#[test]
fn an_invalid_flag_value_is_still_an_operational_error_on_stderr() {
    let output = assert_cmd::Command::cargo_bin("vitest-dedup")
        .expect("binary")
        .args([".", "--reporters", "bogus"])
        .output()
        .expect("run");
    assert_eq!(output.status.code(), Some(2), "expected exit 2");
    assert!(output.stdout.is_empty(), "error text leaked to stdout");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("bogus"),
        "the offending value should be named"
    );
}

/// Regression fixture for CLI reporting: a hostile filename reaches stderr sanitized.
#[test]
fn a_hostile_filename_reaches_stderr_sanitized() {
    let dir = tempfile::tempdir().expect("tempdir");
    // U+202E only, deliberately: Windows rejects control characters such as ESC in a
    // filename outright (`InvalidFilename`), so including one made this test fail on
    // windows-latest for a reason unrelated to what it checks. A bidi override is a legal
    // NTFS filename and proves the same property -- that an untrusted filename reaches
    // stderr stripped. ESC handling itself is covered by `terminal_safe`'s own unit tests.
    let hostile = dir.path().join("a\u{202e}b.test.ts");
    // Invalid UTF-8 makes the file unreadable, which routes its name into a diagnostic.
    std::fs::write(&hostile, [0xff, 0xfe, 0xfd]).expect("write");

    let output = assert_cmd::Command::cargo_bin("vitest-dedup")
        .expect("binary")
        .arg(dir.path())
        .args(["--reporters", "jsonl"])
        .output()
        .expect("run");
    let stderr = String::from_utf8_lossy(&output.stderr);

    // Assert the *stripped* filename is present, not merely that some "a" and "b" occur --
    // an earlier version of this test checked the latter and passed vacuously when the name
    // never reached stderr at all, which is the same silent-success shape it exists to catch.
    assert!(
        stderr.contains("ab.test.ts"),
        "the sanitized filename should appear in stderr: {stderr}"
    );
    assert!(
        !stderr.contains('\u{202e}'),
        "U+202E survived into stderr: {stderr}"
    );
}

/// `--output` creates the directories its prefix names.
///
/// A reporter writing into `reports/2026-09/run` must not fail because `reports/2026-09` does
/// not exist yet -- the prefix is a path the caller chose, not a directory they were asked to
/// prepare. Covers the `create_dir_all` arm, which no other test reaches because every other
/// `--output` in this suite points straight at a temp directory that already exists.
#[test]
fn output_creates_the_directories_its_prefix_names() {
    let directory = single_file_project("math.test.ts", DUPLICATE_PAIR);
    let root = directory.path();
    let prefix = root.join("nested").join("deeper").join("report");

    let (_, _, stderr) = run_cli(
        root,
        &["--reporters", "json", "--output", prefix.to_str().unwrap()],
    );

    assert!(
        prefix.with_extension("json").exists(),
        "the report is written through directories that did not exist: {stderr}"
    );
    let report = read_json_report(&prefix);
    assert_eq!(report["testsAnalyzed"], 2, "{report:#?}");
}
