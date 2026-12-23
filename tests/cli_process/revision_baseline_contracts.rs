//! revision baseline contracts for the process-level CLI contracts.
use super::*;

/// P4 flagship: `--baseline-from-ref HEAD` treats the base revision's findings as accepted,
/// so a PR touching nothing about the duplicates gates clean -- while the finding itself
/// stays in every report, marked like any baselined debt. The containment is asserted
/// operationally: the flag works in a repo whose analysis would otherwise be identical.
#[test]
fn baseline_from_ref_accepts_the_base_revisions_findings() {
    // The duplicate pair is committed; the working tree is identical to it.
    let directory = single_file_project("math.test.ts", DUPLICATE_PAIR);
    let root = directory.path();
    init_repository(root);

    // Without the flag: the gate fails.
    let (code, _, _) = run_cli(root, &[]);
    assert_eq!(
        code,
        Some(1),
        "the pair must fail the gate without the flag"
    );

    // With the flag: the base revision's finding is accepted debt, and the report says both
    // the source of that answer and the finding's marked status.
    let prefix = root.join("report");
    let (code, stdout, stderr) = run_cli(
        root,
        &[
            "--baseline-from-ref",
            "HEAD",
            "--fail-on-new",
            "0",
            "--reporters",
            "terminal,json",
            "--output",
            prefix.to_str().unwrap(),
        ],
    );
    assert_eq!(
        code,
        Some(0),
        "the committed pair is the base's own debt: {stderr}"
    );
    assert!(
        stderr.contains("baseline from HEAD: 1 finding(s)"),
        "the run must state what the base revision contributed: {stderr}"
    );
    assert!(
        stdout.contains("[baselined]"),
        "the finding stays visible, marked as accepted: {stdout}"
    );
    let report = read_json_report(&prefix);
    assert_eq!(report["modes"]["baselineApplied"], true);
    assert_eq!(report["modes"]["baselined"], 1);
    assert_eq!(report["modes"]["newFindings"], 0);
}

/// The base revision's titles render as its own committed Vitest major: an upgrade that
/// makes two titles collide is new, and the same declaration on both sides keeps the
/// collision baselined. A base without metadata takes `--vitest-major`, else proves only
/// what every major agrees on, and never reads the working tree's declaration.
#[test]
fn baseline_from_ref_renders_base_titles_with_its_committed_major() {
    let source = "import { expect, test } from 'vitest'\n\
                      test('named abc', () => { expect(1).toBe(1) })\n\
                      test.each([{ v: 'abc' }])('named $v', ({ v }) => { expect(v).toBe('abc') })\n";
    let manifest = |major: u64| format!(r#"{{"devDependencies":{{"vitest":"^{major}.0.0"}}}}"#);
    let new_findings = |root: &std::path::Path, extra: &[&str]| {
        let prefix = root.join("report");
        let mut arguments = vec![
            "--baseline-from-ref",
            "HEAD",
            "--rule",
            "parameterization-candidate=off",
            "--reporters",
            "json",
            "--output",
            prefix.to_str().unwrap(),
        ];
        arguments.extend_from_slice(extra);
        let (_, _, stderr) = run_cli(root, &arguments);
        let report = read_json_report(&prefix);
        assert_eq!(report["findings"].as_array().unwrap().len(), 1, "{stderr}");
        report["modes"]["newFindings"].clone()
    };
    let declared = single_file_project("named.test.ts", source);
    let root = declared.path();
    std::fs::write(root.join("package.json"), manifest(4)).unwrap();
    init_repository(root);
    std::fs::write(root.join("package.json"), manifest(5)).unwrap();
    assert_eq!(
        new_findings(root, &[]),
        1,
        "the upgrade introduced the collision"
    );
    git(root, &["commit", "-qam", "upgrade"]);
    assert_eq!(
        new_findings(root, &[]),
        0,
        "the base already declared Vitest 5"
    );

    let undeclared = single_file_project("named.test.ts", source);
    let root = undeclared.path();
    init_repository(root);
    assert_eq!(new_findings(root, &["--vitest-major", "5"]), 0);
    std::fs::write(root.join("package.json"), manifest(5)).unwrap();
    assert_eq!(
        new_findings(root, &[]),
        1,
        "the uncommitted declaration does not answer for the base"
    );
}

/// A base revision that predates the duplication accepts nothing, so the pair is new and
/// the gate fails -- the flag can only accept what the base actually had, never paper over
/// the working tree.
#[test]
fn baseline_from_ref_accepts_nothing_the_base_revision_did_not_have() {
    // Commit an empty tree, THEN add the duplicate pair uncommitted.
    let directory = single_file_project("placeholder.test.ts", CLEAN_TESTS);
    let root = directory.path();
    init_repository(root);
    std::fs::write(root.join("dirty.test.ts"), DUPLICATE_PAIR).unwrap();

    let (code, _, stderr) = run_cli(
        root,
        &[
            "--baseline-from-ref",
            "HEAD",
            "--fail-on-new",
            "0",
            "--threshold",
            "100",
        ],
    );
    assert_eq!(
        code,
        Some(1),
        "a finding the base lacks is new, and new errors gate"
    );
    assert!(
        stderr.contains("baseline from HEAD: 0 finding(s)"),
        "the empty base must be stated, not silently treated as no flag: {stderr}"
    );
}

/// The review-found geometry: the analysis root is a SUBDIRECTORY of the git repository.
/// `ls-tree` run from there lists paths relative to it; a read that resolved those paths from
/// the repository root would silently read the wrong files (or fail), and the baseline would
/// be computed from nothing. Blobs are now read by the object id `ls-tree` lists. Pinned from
/// `src/`: a committed duplicate pair under a subdirectory must still be accepted from the
/// base revision.
#[test]
fn baseline_from_ref_works_when_the_analysis_root_is_below_the_git_root() {
    // One git repository; the duplicate pair is committed under packages/app/ -- committed
    // by the OUTER repository (a nested `git init` would make the subdirectory its own root
    // and the geometry under test would vanish).
    let repository = single_file_project("placeholder.test.ts", CLEAN_TESTS);
    let root = repository.path();
    init_repository(root);
    let package = root.join("packages").join("app");
    std::fs::create_dir_all(&package).unwrap();
    std::fs::write(package.join("math.test.ts"), DUPLICATE_PAIR).unwrap();
    for arguments in [
        ["add", "."].as_slice(),
        ["commit", "-qm", "add package"].as_slice(),
    ] {
        assert!(std::process::Command::new("git")
            .args(arguments)
            .current_dir(root)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .status()
            .unwrap()
            .success());
    }

    // The analysis root is packages/app: a subdirectory of the git repository.
    let (code, stdout, stderr) = run_cli(&package, &["--baseline-from-ref", "HEAD"]);
    assert_eq!(
        code,
        Some(0),
        "the committed pair under packages/app is the base's own debt: {stderr}"
    );
    assert!(
        stderr.contains("baseline from HEAD: 1 finding(s)"),
        "{stderr}"
    );
    assert!(stdout.contains("[baselined]"), "{stdout}");
}

/// The revision is validated like `--changed-since`'s: a flag-looking or empty revision is
/// an operational error (exit 2), never an injection into a git invocation.
#[test]
fn baseline_from_ref_rejects_an_invalid_revision() {
    let directory = single_file_project("math.test.ts", DUPLICATE_PAIR);
    let root = directory.path();
    init_repository(root);
    // `--exec` as a separate arg is rejected by the CLI grammar itself; the `=` form
    // reaches this tool's own validation, which must still refuse it -- a revision is data,
    // never a flag, whichever spelling delivered it.
    let (code, _, stderr) = run_cli(root, &["--baseline-from-ref=--exec"]);
    assert_eq!(code, Some(2));
    assert!(
        stderr.contains("invalid --baseline-from-ref revision"),
        "{stderr}"
    );
}

/// Refusals keep listing order: an oversized base file listed before an unreadable entry (a
/// gitlink named like a test file) still gets its skip line before the run fails, as it did
/// when each file was read in turn.
#[test]
fn baseline_from_ref_reports_earlier_skips_before_a_later_refusal() {
    let directory = single_file_project("c-ok.test.ts", DUPLICATE_PAIR);
    let root = directory.path();
    std::fs::write(root.join("a-huge.test.ts"), "x".repeat(8 * 1024 * 1024 + 1)).unwrap();
    init_repository(root);
    // A gitlink's commit need not exist in this repository.
    git(
        root,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            "160000",
            "1234567890123456789012345678901234567890",
            "b-vendor.test.ts",
        ],
    );
    git(root, &["commit", "-qm", "gitlink"]);
    let (code, _, stderr) = run_cli(root, &["--baseline-from-ref", "HEAD"]);
    assert_eq!(code, Some(2), "{stderr}");
    let skip = stderr
        .find("skipping a-huge.test.ts in the base revision: exceeds the byte limit")
        .unwrap_or_else(|| panic!("the earlier skip is reported: {stderr}"));
    let refusal = stderr
        .find("git failed while reading base file `b-vendor.test.ts`")
        .unwrap_or_else(|| panic!("the gitlink is refused: {stderr}"));
    assert!(skip < refusal, "skip before refusal: {stderr}");
}
