//! file baseline contracts for the process-level CLI contracts.
use super::*;

#[test]
/// End to end: record a baseline, re-run, and the finding passes the gate while staying on
/// screen marked `[baselined]` -- visible debt, not hidden debt.
fn a_baselined_finding_passes_the_gate_and_is_still_visible_in_every_report() {
    let directory = single_file_project("math.test.ts", DUPLICATE_PAIR);
    let root = directory.path();

    // Before any baseline: the gate fails. Without this the rest proves nothing.
    let (code, _, _) = run_cli(root, &[]);
    assert_eq!(code, Some(1), "the pair must fail the gate to begin with");

    // Record it.
    let baseline = record_baseline(root, "vitest-dedup-baseline.json");

    // Apply it: clean exit, finding still on screen, marked rather than hidden.
    let prefix = root.join("report");
    let (code, stdout, stderr) = run_cli(
        root,
        &[
            "--baseline",
            baseline.to_str().unwrap(),
            "--reporters",
            "terminal,json",
            "--output",
            prefix.to_str().unwrap(),
        ],
    );
    assert_eq!(code, Some(0), "a baselined finding must not fail the gate");
    assert!(
        stdout.contains("duplicate-test") && stdout.contains("math.test.ts"),
        "the finding must stay in the report, not disappear: {stdout}"
    );
    assert!(
        stdout.contains("[baselined]"),
        "a suppressed finding must be labeled as such: {stdout}"
    );
    assert!(
        stdout.contains("Baseline: 1 accepted"),
        "the summary must say how much is accepted: {stdout}"
    );
    assert!(
        stderr.contains("do not affect the quality gate"),
        "{stderr}"
    );

    let report = read_json_report(&prefix);
    assert_eq!(report["findings"].as_array().unwrap().len(), 1);
    assert_eq!(report["findings"][0]["baselined"], true);
    assert_eq!(report["modes"]["baselined"], 1);
    assert_eq!(report["modes"]["newFindings"], 0);
    assert_eq!(report["modes"]["baselineApplied"], true);
}

#[test]
/// P3: the directive beside one participant removes the finding, the summary says so, and
/// `--update-baseline` on the suppressed tree records nothing -- a baseline records accepted
/// debt, and a suppressed finding claims there is none.
fn inline_suppression_removes_the_finding_and_outranks_the_baseline() {
    // The directive sits on the line before the first declaration of the pair.
    let source = DUPLICATE_PAIR.replace(
            "        test('adds numbers', () => {",
            "        // vitest-dedup-disable-next-line these two are deliberately parallel examples\n        test('adds numbers', () => {",
        );
    let directory = single_file_project("math.test.ts", &source);
    let root = directory.path();

    // Suppressed: the gate passes and the run says why.
    let prefix = root.join("report");
    let (code, stdout, stderr) = run_cli(
        root,
        &[
            "--reporters",
            "terminal,json",
            "--output",
            prefix.to_str().unwrap(),
        ],
    );
    assert_eq!(
        code,
        Some(0),
        "a suppressed pair must not fail the gate: {stderr}"
    );
    assert!(
        stdout.contains("1 finding suppressed by inline directive"),
        "the removal must be visible in the summary: {stdout}"
    );
    let report = read_json_report(&prefix);
    assert_eq!(report["findings"].as_array().unwrap().len(), 0);
    assert_eq!(report["modes"]["suppressionsApplied"], 1);

    // Precedence: `--update-baseline` on the suppressed tree records NOTHING, because the
    // finding never survives to the writer -- a baseline is a record of accepted debt, and
    // a suppressed finding is a claim that there is none.
    let baseline = root.join("baseline.json");
    let (code, _, stderr) = run_cli(
        root,
        &[
            "--baseline",
            baseline.to_str().unwrap(),
            "--update-baseline",
        ],
    );
    assert_eq!(code, Some(0), "{stderr}");
    assert!(
        stderr.contains("0 finding(s) recorded"),
        "the suppressed finding must never reach the baseline writer: {stderr}"
    );

    // The unsuppressed twin, same tree: a directive beside only one of the pair's
    // participants would not be enough -- both participants must be checked. Here neither
    // is, on a fresh copy without any directive: it fires.
    let plain = single_file_project("math.test.ts", DUPLICATE_PAIR);
    let (code, _, _) = run_cli(plain.path(), &[]);
    assert_eq!(code, Some(1), "without a directive the pair still fires");
}

/// Regression fixture for CLI reporting: fail on new fires only above its limit.
#[test]
fn fail_on_new_fires_only_above_its_limit() {
    let directory = single_file_project("math.test.ts", DUPLICATE_PAIR);
    let root = directory.path();
    let baseline = record_baseline(root, "baseline.json");
    let baseline_arg = baseline.to_str().unwrap();

    // Exactly one finding is now new.
    std::fs::write(root.join("more.test.ts"), OTHER_DUPLICATE_PAIR).unwrap();
    let prefix = root.join("report");
    let (_, _, _) = run_cli(
        root,
        &[
            "--baseline",
            baseline_arg,
            "--reporters",
            "json",
            "--output",
            prefix.to_str().unwrap(),
        ],
    );
    assert_eq!(
        read_json_report(&prefix)["modes"]["newFindings"],
        1,
        "sanity: the boundary cases below are meaningless unless this is exactly 1"
    );

    // `--fail-on-new N` fails when *more than* N are new, so 1 passes at 1 and fails at 0.
    // `--threshold 100` isolates this gate from the severity gate, which at its default of 0
    // would fail on the same error-severity finding and make both boundaries read `1`.
    assert_eq!(
        fail_on_new_code(root, baseline_arg, "1"),
        Some(0),
        "1 new finding is within a limit of 1"
    );
    assert_eq!(
        fail_on_new_code(root, baseline_arg, "0"),
        Some(1),
        "exceeding --fail-on-new is a quality-gate failure (1), never an operational one (2)"
    );

    // The two gates are additive, never alternatives: a generous `--fail-on-new` must not
    // rescue a run the severity gate already fails, or it would become a way to raise the
    // threshold without saying so.
    let (code, _, _) = run_cli(root, &["--baseline", baseline_arg, "--fail-on-new", "99"]);
    assert_eq!(code, Some(1));
}

/// Regression fixture for CLI reporting: update baseline refuses to record an incomplete
/// run.
#[test]
fn update_baseline_refuses_to_record_an_incomplete_run() {
    // An incomplete run does not know what it would be accepting, and a baseline written from
    // one silently accepts everything it could not see the first time a complete run finds it.
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    // An ambient-`globals` file with no config: extraction yields nothing and the run is
    // marked incomplete, the same shape `--fail-on-incomplete` exists for.
    std::fs::write(
        root.join("ambient.test.ts"),
        "test('ambient', () => { expect(1).toBe(1); });",
    )
    .unwrap();
    let baseline = root.join("baseline.json");

    let (code, _, stderr) = run_cli(
        root,
        &[
            "--baseline",
            baseline.to_str().unwrap(),
            "--update-baseline",
        ],
    );
    assert_eq!(code, Some(2), "{stderr}");
    assert!(stderr.contains("refusing to write baseline"), "{stderr}");
    assert!(!baseline.exists(), "no partial baseline may be left behind");
}

#[test]
fn a_stale_baseline_is_an_operational_error_not_a_wall_of_new_findings() {
    // A baseline computed against a different fingerprint derivation matches nothing. Treating
    // that as "everything is new" would look exactly like a sudden mass regression and would
    // be acted on as one; it is a broken input, so it exits 2.
    let directory = single_file_project("math.test.ts", DUPLICATE_PAIR);
    let root = directory.path();
    let baseline = root.join("baseline.json");
    std::fs::write(
        &baseline,
        r#"{"schemaVersion":1,"fingerprintVersion":"vitestDedupFingerprint/v0","findings":[]}"#,
    )
    .unwrap();

    let (code, _, stderr) = run_cli(root, &["--baseline", baseline.to_str().unwrap()]);
    assert_eq!(code, Some(2), "{stderr}");
    assert!(stderr.contains("fingerprint version"), "{stderr}");
    assert!(stderr.contains("--update-baseline"), "{stderr}");
}
