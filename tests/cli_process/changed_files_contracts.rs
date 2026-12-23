//! changed files contracts for the process-level CLI contracts.
use super::*;

#[test]
fn changed_since_reports_an_incomplete_run_rather_than_a_false_clean() {
    // The failure this whole design exists to prevent. The file that changed is clean; the
    // duplication lives in a file nobody touched. A changed-files run has nothing to report --
    // and must not let that be read as "the repository is clean".
    let directory = single_file_project("clean.test.ts", CLEAN_TESTS);
    let root = directory.path();
    std::fs::write(root.join("dirty.test.ts"), DUPLICATE_PAIR).unwrap();
    init_repository(root);
    std::fs::write(
        root.join("clean.test.ts"),
        format!("{CLEAN_TESTS}\n// touched\n"),
    )
    .unwrap();

    let prefix = root.join("report");
    let (code, stdout, stderr) = run_cli(
        root,
        &[
            "--changed-since",
            "HEAD",
            "--reporters",
            "terminal,json",
            "--output",
            prefix.to_str().unwrap(),
        ],
    );

    let report = read_json_report(&prefix);
    assert_eq!(
        report["findings"].as_array().unwrap().len(),
        0,
        "the changed file really is clean"
    );
    assert_eq!(
        report["incomplete"], true,
        "an empty changed-files report that withheld a real finding is not a clean run"
    );
    assert_eq!(report["modes"]["withheldUnchanged"], 1);
    assert_eq!(report["modes"]["changedScope"], true);
    assert!(
        stdout.contains("CHANGED-FILES RUN") && stdout.contains("withheld"),
        "the report must say why it cannot speak for the repository: {stdout}"
    );
    assert!(stderr.contains("withheld"), "{stderr}");
    assert_eq!(
        code,
        Some(0),
        "no reported finding means the gate passes -- which is exactly why `incomplete` has \
             to carry the caveat"
    );

    // And CI that refuses degraded runs gets the operational error it asked for.
    let (code, _, _) = run_cli(root, &["--changed-since", "HEAD", "--fail-on-incomplete"]);
    assert_eq!(code, Some(2));
}

#[test]
fn changed_since_still_reports_a_finding_in_a_file_that_changed() {
    let directory = single_file_project("dirty.test.ts", DUPLICATE_PAIR);
    let root = directory.path();
    std::fs::write(root.join("clean.test.ts"), CLEAN_TESTS).unwrap();
    init_repository(root);
    std::fs::write(
        root.join("dirty.test.ts"),
        format!("{DUPLICATE_PAIR}\n// touched\n"),
    )
    .unwrap();

    let prefix = root.join("report");
    let (code, _, _) = run_cli(
        root,
        &[
            "--changed-since",
            "HEAD",
            "--reporters",
            "json",
            "--output",
            prefix.to_str().unwrap(),
        ],
    );
    let report = read_json_report(&prefix);
    assert_eq!(report["findings"].as_array().unwrap().len(), 1);
    assert_eq!(report["modes"]["withheldUnchanged"], 0);
    assert_eq!(
        report["incomplete"], false,
        "a changed-files run that withheld nothing is a full run's report and must not cry \
             wolf about coverage"
    );
    assert_eq!(code, Some(1));
}

#[test]
fn changed_since_finds_a_cross_file_duplicate_whose_twin_is_unchanged() {
    // The trap: `cross-file-duplicate` compares across files. Analysis therefore covers the
    // whole corpus and only findings are filtered -- had the corpus been restricted to changed
    // files, the twin would never have been extracted and this run would have reported the
    // changed file as clean.
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let shared = r#"
            import { test, expect } from 'vitest';

            test('shared behavior', () => {
                const total = 2 + 2;
                expect(total).toBe(4);
            });
        "#;
    std::fs::write(root.join("a.test.ts"), shared).unwrap();
    std::fs::write(root.join("b.test.ts"), shared).unwrap();
    init_repository(root);
    std::fs::write(root.join("a.test.ts"), format!("{shared}\n// touched\n")).unwrap();

    let prefix = root.join("report");
    run_cli(
        root,
        &[
            "--changed-since",
            "HEAD",
            "--rule",
            "cross-file-duplicate=error",
            "--reporters",
            "json",
            "--output",
            prefix.to_str().unwrap(),
        ],
    );
    let report = read_json_report(&prefix);
    let findings = report["findings"].as_array().unwrap();
    assert_eq!(
        findings.len(),
        1,
        "the unchanged twin must still be analyzed and reported: {report:#?}"
    );
    assert_eq!(findings[0]["rule"], "cross-file-duplicate");
}

#[test]
fn changed_since_against_a_missing_revision_is_an_operational_error() {
    let directory = single_file_project("a.test.ts", CLEAN_TESTS);
    let root = directory.path();
    init_repository(root);

    let (code, _, stderr) = run_cli(root, &["--changed-since", "no-such-ref"]);
    assert_eq!(
        code,
        Some(2),
        "an unresolvable revision must not be a silent empty analysis: {stderr}"
    );
    assert!(stderr.contains("does not resolve to a commit"), "{stderr}");
}

#[test]
fn changed_since_outside_a_git_repository_is_an_operational_error() {
    let directory = single_file_project("a.test.ts", CLEAN_TESTS);
    let root = directory.path();

    let (code, _, stderr) = run_cli(root, &["--changed-since", "HEAD"]);
    assert_eq!(code, Some(2), "{stderr}");
    assert!(stderr.contains("requires a Git repository"), "{stderr}");
}

#[test]
fn changed_since_in_a_shallow_clone_is_an_operational_error_naming_the_fix() {
    // A shallow clone is the dangerous case: `HEAD~1` or a base branch may exist as a name
    // while its history does not, so the diff is silently wrong rather than obviously absent.
    // GitHub Actions checks out depth 1 by default, which makes this the single most likely
    // way `--changed-since` gets used wrongly in CI.
    let origin = tempfile::tempdir().unwrap();
    std::fs::write(origin.path().join("a.test.ts"), CLEAN_TESTS).unwrap();
    init_repository(origin.path());
    std::fs::write(
        origin.path().join("a.test.ts"),
        format!("{CLEAN_TESTS}\n// second\n"),
    )
    .unwrap();
    git(origin.path(), &["commit", "-qam", "second"]);

    let workspace = tempfile::tempdir().unwrap();
    let clone = workspace.path().join("shallow");
    git(
        workspace.path(),
        &[
            "clone",
            "-q",
            "--depth",
            "1",
            "--no-local",
            &format!("file://{}", origin.path().display()),
            clone.to_str().unwrap(),
        ],
    );

    let (code, _, stderr) = run_cli(&clone, &["--changed-since", "HEAD"]);
    assert_eq!(code, Some(2), "{stderr}");
    assert!(stderr.contains("shallow clone"), "{stderr}");
    assert!(stderr.contains("fetch-depth: 0"), "{stderr}");
}
