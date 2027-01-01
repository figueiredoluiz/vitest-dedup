//! Existing quality exits contracts, sharing the original fixtures.
use super::*;

/// Regression fixture for public documentation: exit code 0 on a clean corpus.
#[test]
fn exit_code_0_on_a_clean_corpus() {
    let codes = exit_code_table();
    documented_meaning(&codes, 0);

    let dir = tempfile::tempdir().unwrap();
    write_clean_fixture(dir.path());
    let mut cmd = Command::cargo_bin("vitest-dedup").unwrap();
    cmd.arg(dir.path());
    cmd.assert().code(0);
}

/// Regression fixture for public documentation: exit code 1 on an error severity finding at the
/// default threshold.
#[test]
fn exit_code_1_on_an_error_severity_finding_at_the_default_threshold() {
    let codes = exit_code_table();
    documented_meaning(&codes, 1);

    let dir = tempfile::tempdir().unwrap();
    write_duplicate_fixture(dir.path());
    let mut cmd = Command::cargo_bin("vitest-dedup").unwrap();
    cmd.arg(dir.path());
    cmd.assert().code(1);
}

#[test]
fn exit_code_0_when_a_nonzero_threshold_permits_the_error_rate() {
    let codes = exit_code_table();
    let meaning = documented_meaning(&codes, 0);
    assert!(
        meaning.to_lowercase().contains("threshold"),
        "README's exit-0 row should describe the threshold rule this test exercises; parsed: \
         {meaning:?}"
    );

    let dir = tempfile::tempdir().unwrap();
    write_duplicate_fixture(dir.path());
    let mut cmd = Command::cargo_bin("vitest-dedup").unwrap();
    cmd.arg(dir.path());
    cmd.args(["--threshold", "100"]);
    cmd.assert().code(0);
}

#[test]
fn exit_code_2_on_a_bad_config_path() {
    let codes = exit_code_table();
    let meaning = documented_meaning(&codes, 2);
    assert!(
        meaning.to_lowercase().contains("config"),
        "README's exit-2 row should mention configuration; parsed: {meaning:?}"
    );

    let dir = tempfile::tempdir().unwrap();
    write_clean_fixture(dir.path());
    let mut cmd = Command::cargo_bin("vitest-dedup").unwrap();
    cmd.arg(dir.path());
    cmd.args(["--config", "does-not-exist.json"]);
    cmd.assert().code(2);
}

#[test]
fn exit_code_2_on_fail_on_incomplete_with_a_degraded_run() {
    let codes = exit_code_table();
    let meaning = documented_meaning(&codes, 2);
    assert!(
        meaning.contains("--fail-on-incomplete"),
        "README's exit-2 row should name --fail-on-incomplete; parsed: {meaning:?}"
    );

    let dir = tempfile::tempdir().unwrap();
    write_degraded_fixture(dir.path());
    let mut cmd = Command::cargo_bin("vitest-dedup").unwrap();
    cmd.arg(dir.path());
    cmd.arg("--fail-on-incomplete");
    cmd.assert().code(2);
}
