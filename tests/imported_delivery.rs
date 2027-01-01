use assert_cmd::Command;
use std::path::Path;
#[path = "support/git.rs"]
mod fixture_git;
use vitest_dedup::model::Rule;

const HELPER: &str = "import { test, expect } from 'vitest';\nexport function run() {\n  test('first', () => { expect('helper source marker').toBe('helper source marker'); });\n  test('second', () => { expect('helper source marker').toBe('helper source marker'); });\n}\n";

/// Writes a first-party runner with two declarations and a caller that registers them twice.
fn fixture() -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("runner.ts"), HELPER).unwrap();
    std::fs::write(
        directory.path().join("caller.test.ts"),
        "import { run } from './runner'; run(); run();",
    )
    .unwrap();
    directory
}

/// Runs the standalone analyzer with a deterministic JSON report and selected duplicate rule.
fn command(root: &Path) -> Command {
    let mut command = Command::cargo_bin("vitest-dedup").unwrap();
    command.arg(root);
    for rule in Rule::ALL {
        command.args([
            "--rule",
            &format!(
                "{}={}",
                rule.id(),
                if *rule == Rule::DuplicateTest {
                    "error"
                } else {
                    "off"
                }
            ),
        ]);
    }
    command
}

/// Reads the analyzer's JSON report from the isolated fixture root.
fn report(root: &Path) -> serde_json::Value {
    serde_json::from_str(&std::fs::read_to_string(root.join("report.json")).unwrap()).unwrap()
}

#[test]
/// Requires helper source bytes to drive HTML snippets and inline suppression decisions.
fn imported_helper_sources_supply_html_snippets_and_source_suppressions() {
    helper_sources_drive_snippets_and_suppressions(&[]);
}

/// A helper under a subdirectory with the same file name as a root helper does not take the root
/// helper's suppression, whatever directory the analyzer runs from.
#[test]
fn the_analyzer_keeps_helper_identities_whatever_the_working_directory() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::create_dir(root.join("sub")).unwrap();
    std::fs::write(
        root.join("runner.ts"),
        "import { test, expect } from 'vitest';\nexport function run() {\n  // vitest-dedup-disable-next-line owned unrelated\n  test('different', () => { expect(100).toBe(100); });\n}\n",
    )
    .unwrap();
    std::fs::write(
        root.join("sub/runner.ts"),
        "import { test, expect } from 'vitest';\nexport function run() {\n  test('a', () => { expect(1).toBe(1); });\n  test('b', () => { expect(1).toBe(1); });\n}\n",
    )
    .unwrap();
    for caller in ["caller.test.ts", "sub/caller.test.ts"] {
        std::fs::write(root.join(caller), "import { run } from './runner'; run();").unwrap();
    }
    for directory in [root.to_path_buf(), root.join("sub")] {
        command(root)
            .current_dir(&directory)
            .args(["--reporters", "json", "--output"])
            .arg(root.join("report"))
            .assert()
            .code(1);
        let result = report(root);
        assert_eq!(
            result["findings"].as_array().unwrap().len(),
            1,
            "{directory:?}"
        );
        assert_eq!(
            result["findings"][0]["locations"][0]["path"],
            "sub/runner.ts"
        );
    }
}

/// Runs the fixture with `environment`, then again with its first test suppressed in the helper.
fn helper_sources_drive_snippets_and_suppressions(environment: &[(&str, &str)]) {
    let directory = fixture();
    let root = directory.path();
    command(root)
        .envs(environment.iter().copied())
        .args(["--reporters", "json,html", "--output"])
        .arg(root.join("report"))
        .assert()
        .code(1);
    let first = report(root);
    // Two invocations of one template: the written pair and each invocation's twin pair.
    assert_eq!(first["testsAnalyzed"], 4);
    assert_eq!(first["findings"].as_array().unwrap().len(), 3);
    assert_eq!(first["findings"][0]["locations"][0]["path"], "runner.ts");
    assert_eq!(
        first["findings"][0]["registrationFiles"][0][0],
        "caller.test.ts"
    );
    let html = std::fs::read_to_string(root.join("report.html")).unwrap();
    assert!(
        html.contains("helper source marker"),
        "the snippet must come from the undiscovered helper source"
    );
    let suppressed = HELPER.replace(
        "  test('first'",
        "  // vitest-dedup-disable-next-line owned intentional pair\n  test('first'",
    );
    std::fs::write(root.join("runner.ts"), suppressed).unwrap();
    command(root)
        .envs(environment.iter().copied())
        .args(["--reporters", "json", "--output"])
        .arg(root.join("report"))
        .assert()
        .code(1);
    let second = report(root);
    // Suppressing `first` removes every finding it joins; the second invocation pair remains.
    assert_eq!(second["testsAnalyzed"], 4);
    assert_eq!(
        second["findings"].as_array().unwrap().len(),
        1,
        "{}",
        second["findings"]
    );
    // Both invocations of the suppressed template are distinct declarations.
    assert_eq!(second["modes"]["suppressionsApplied"], 2);
}

#[test]
/// Requires current file baselines to retain imported declaration/caller identity.
fn imported_findings_roundtrip_through_a_current_file_baseline() {
    let directory = fixture();
    let root = directory.path();
    let baseline = root.join("baseline.json");
    command(root)
        .arg("--baseline")
        .arg(&baseline)
        .arg("--update-baseline")
        .assert()
        .success();
    command(root)
        .arg("--baseline")
        .arg(&baseline)
        .args(["--reporters", "json", "--output"])
        .arg(root.join("report"))
        .assert()
        .success();
    let result = report(root);
    assert_eq!(result["testsAnalyzed"], 4);
    assert_eq!(result["findings"].as_array().unwrap().len(), 3);
    assert_eq!(result["findings"][0]["baselined"], true);
    assert_eq!(result["modes"]["baselined"], 3);
}

#[test]
/// Keeps mixed successful/refused extraction incomplete and prevents baseline updates.
fn an_extracted_and_refused_file_remains_incomplete_and_cannot_update_a_baseline() {
    let directory = fixture();
    let root = directory.path();
    std::fs::write(
        root.join("caller.test.ts"),
        "import { run } from './runner'; run(); run(setup());",
    )
    .unwrap();
    command(root)
        .args(["--reporters", "json", "--output"])
        .arg(root.join("report"))
        .arg("--fail-on-incomplete")
        .assert()
        .code(2);
    let result = report(root);
    assert_eq!(result["testsAnalyzed"], 2);
    assert_eq!(result["findings"].as_array().unwrap().len(), 0);
    assert_eq!(result["incomplete"], true);
    assert_eq!(result["unresolvedTests"], 2);
    command(root)
        .arg("--baseline")
        .arg(root.join("baseline.json"))
        .arg("--update-baseline")
        .assert()
        .code(2);
    assert!(!root.join("baseline.json").exists());
}

/// Runs fixture Git commands without inheriting another repository's Git environment.
fn git(root: &Path, args: &[&str]) {
    let output = fixture_git::command(root).args(args).output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[path = "imported_delivery/hooks.rs"]
mod hooks;
#[path = "imported_delivery/revisions.rs"]
mod revisions;
