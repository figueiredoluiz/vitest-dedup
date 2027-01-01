//! Existing reporter modes contracts, sharing the original fixtures.
use super::*;

#[test]
fn every_documented_reporter_is_accepted_by_the_reporters_flag() {
    for (name, _destination) in reporter_table() {
        ParsedArgs::parse_from(["vitest-dedup", "--reporters", &name]).unwrap_or_else(|error| {
            panic!(
                "docs/reports.md documents `{name}` as a reporter, but \
                 `--reporters {name}` was rejected: {error}"
            )
        });
    }
}

#[test]
fn stdout_reporters_write_to_stdout_and_create_no_file_report() {
    for (name, destination) in reporter_table() {
        if !destination.eq_ignore_ascii_case("stdout") {
            continue;
        }
        let dir = tempfile::tempdir().unwrap();
        write_duplicate_fixture(dir.path());
        let mut cmd = Command::cargo_bin("vitest-dedup").unwrap();
        cmd.current_dir(dir.path());
        cmd.arg(dir.path());
        cmd.args(["--reporters", &name, "--threshold", "100"]);
        let output = cmd.output().unwrap();
        assert!(
            output.status.success(),
            "stdout reporter `{name}` failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert!(
            !stdout.trim().is_empty(),
            "docs/reports.md documents `{name}`'s destination as stdout, but nothing was \
             written to stdout"
        );
        assert!(
            !dir.path().join("reports").exists(),
            "docs/reports.md documents `{name}` as stdout-only, but running it also created a \
             `reports/` directory (the default file-reporter location)"
        );
    }
}

#[test]
fn file_reporters_write_a_file_and_never_dump_report_content_to_stdout() {
    for (name, destination) in reporter_table() {
        if !destination.eq_ignore_ascii_case("file") {
            continue;
        }
        let dir = tempfile::tempdir().unwrap();
        write_duplicate_fixture(dir.path());
        let prefix = dir.path().join("out");
        let mut cmd = Command::cargo_bin("vitest-dedup").unwrap();
        cmd.arg(dir.path());
        cmd.args(["--reporters", &name, "--output"]);
        cmd.arg(&prefix);
        let output = cmd.output().unwrap();

        // Both documented file reporters today happen to be named after their own file
        // extension (`json` -> `.json`, `html` -> `.html`), matching `ReporterKind::extension`
        // in src/cli.rs. If a future file reporter breaks that naming coincidence, this
        // assertion is the one to update alongside it.
        let report_path = prefix.with_extension(&name);
        assert!(
            report_path.exists(),
            "docs/reports.md documents `{name}`'s destination as a file, but {} was never \
             created",
            report_path.display()
        );
        let report_contents = fs::read_to_string(&report_path).unwrap();
        assert!(
            !report_contents.trim().is_empty(),
            "{} was created but is empty",
            report_path.display()
        );

        let stdout = String::from_utf8(output.stdout).unwrap();
        assert!(
            !stdout.contains("adds one and one"),
            "`{name}` is documented as file-only, but analyzed test content leaked onto \
             stdout: {stdout:?}"
        );
    }
}

/// docs/reports.md states the terminal/JSONL exclusion; the binary rejects the pair with exit 2.
#[test]
fn terminal_and_jsonl_mutual_exclusion_is_documented_and_enforced() {
    // The prose claim itself, checked so a rewording that silently drops the claim is visible --
    // this is not a table, so it cannot go through parse_table, but it must not be able to
    // disappear from the doc without this test noticing.
    assert!(
        REPORTS_DOC.contains("cannot be selected together"),
        "docs/reports.md no longer states the terminal/jsonl mutual exclusion in the wording \
         this test looks for; update the wording check alongside the doc"
    );

    let dir = tempfile::tempdir().unwrap();
    write_clean_fixture(dir.path());
    let mut cmd = Command::cargo_bin("vitest-dedup").unwrap();
    cmd.arg(dir.path());
    cmd.args(["--reporters", "terminal,jsonl"]);
    cmd.assert().failure().code(2);
}
