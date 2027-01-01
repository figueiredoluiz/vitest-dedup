//! Imported-helper revision modes retain current and historical populations.
use super::*;

/// Commit the owned helper and its caller before either revision-mode assertion.
fn committed_fixture() -> tempfile::TempDir {
    let directory = fixture();
    let root = directory.path();
    git(root, &["init", "--quiet"]);
    git(root, &["add", "."]);
    git(
        root,
        &[
            "-c",
            "user.name=Owned fixture",
            "-c",
            "user.email=fixture@example.test",
            "commit",
            "--quiet",
            "-m",
            "owned baseline",
        ],
    );
    directory
}

#[test]
fn changed_callers_are_selected_and_unchanged_callers_are_withheld() {
    let directory = committed_fixture();
    let root = directory.path();
    command(root)
        .args(["--changed-since", "HEAD", "--reporters", "json", "--output"])
        .arg(root.join("report"))
        .assert()
        .code(0);
    let unchanged = report(root);
    assert_eq!(unchanged["testsAnalyzed"], 4);
    assert_eq!(unchanged["findings"].as_array().unwrap().len(), 0);
    assert_eq!(unchanged["modes"]["withheldUnchanged"], 3);
    std::fs::write(
        root.join("caller.test.ts"),
        "import { run } from './runner'; run();",
    )
    .unwrap();
    command(root)
        .args(["--changed-since", "HEAD", "--reporters", "json", "--output"])
        .arg(root.join("report"))
        .assert()
        .code(1);
    let changed = report(root);
    assert_eq!(changed["testsAnalyzed"], 2);
    assert_eq!(changed["findings"].as_array().unwrap().len(), 1);
    assert_eq!(changed["findings"][0]["locations"][0]["path"], "runner.ts");
    assert_eq!(changed["modes"]["withheldUnchanged"], 0);
}

#[test]
fn historical_helper_allowances_are_retained() {
    let directory = committed_fixture();
    let root = directory.path();
    std::fs::write(
        root.join("caller.test.ts"),
        "import { run } from './runner'; run();",
    )
    .unwrap();
    let output = command(root)
        .args([
            "--baseline-from-ref",
            "HEAD",
            "--reporters",
            "json",
            "--output",
        ])
        .arg(root.join("report"))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert!(!String::from_utf8(output.stderr)
        .unwrap()
        .contains("baseline may be partial"));
    let baseline = report(root);
    assert_eq!(baseline["testsAnalyzed"], 2);
    assert_eq!(baseline["findings"].as_array().unwrap().len(), 1);
    assert_eq!(baseline["findings"][0]["baselined"], true);
    assert_eq!(baseline["incomplete"], false);
    assert_eq!(baseline["modes"]["baselineApplied"], true);
    assert_eq!(baseline["modes"]["baselined"], 1);
    assert_eq!(baseline["modes"]["newFindings"], 0);
    assert!(baseline["findings"][0]["fingerprint"]
        .as_str()
        .unwrap()
        .starts_with("vitestDedupFingerprint/v3:"));
}

#[test]
/// A helper finding the base revision suppressed is new once the working tree drops the directive:
/// the base pass reads the committed helper text, so it never records the finding as accepted.
fn the_analyzer_base_pass_applies_committed_helper_suppressions() {
    let directory = fixture();
    let root = directory.path();
    let suppressed = HELPER.replace(
        "  test('first'",
        "  // vitest-dedup-disable-next-line owned intentional pair\n  test('first'",
    );
    std::fs::write(root.join("runner.ts"), suppressed).unwrap();
    git(root, &["init", "--quiet"]);
    git(root, &["add", "."]);
    git(
        root,
        &[
            "-c",
            "user.name=Owned fixture",
            "-c",
            "user.email=fixture@example.test",
            "commit",
            "--quiet",
            "-m",
            "owned suppressed pair",
        ],
    );
    std::fs::write(root.join("runner.ts"), HELPER).unwrap();
    command(root)
        .args(["--baseline-from-ref", "HEAD", "--fail-on-new", "0"])
        .args(["--reporters", "json", "--output"])
        .arg(root.join("report"))
        .assert()
        .code(1);
    let result = report(root);
    // The committed suppression held `first` out of the base, so the two pairs it joins are new
    // and the second invocation pair is baselined.
    assert_eq!(result["findings"].as_array().unwrap().len(), 3, "{result}");
    assert_eq!(result["modes"]["newFindings"], 2, "{result}");
    assert_eq!(result["modes"]["baselined"], 1, "{result}");
    assert_eq!(result["findings"][0]["baselined"], false, "{result}");
}
