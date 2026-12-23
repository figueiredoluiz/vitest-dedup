//! empty run contracts for the process-level CLI contracts.
use super::*;

/// A run whose every file holds only statically empty tables says so, and does not send the
/// reader to `--globals`.
#[test]
fn the_analyzer_names_statically_empty_tables_when_nothing_was_compared() {
    let (code, stderr) = run_files(&[("empty.test.ts", EMPTY_TABLE)]);
    assert_eq!(code, Some(ExitCode::OperationalError.code()), "{stderr}");
    assert!(stderr.contains("statically empty"), "{stderr}");
    assert!(stderr.contains("empty.test.ts"), "{stderr}");
    assert!(!stderr.contains("--globals"), "{stderr}");
    // A suite table proved empty is an empty table, not a suite container.
    let (_, suites) = run_files(&[(
        "empty.test.ts",
        "import { describe } from 'vitest';\ndescribe.each([])('s %s', () => {});\n",
    )]);
    assert!(suites.contains("statically empty"), "{suites}");
    assert!(!suites.contains("only suite containers"), "{suites}");
    // A test inside that table never registers, so the file is still only an empty table.
    let (code, nested) = run_files(&[(
        "empty.test.ts",
        "import { describe, test, expect } from 'vitest';\n\
             describe.each([])('s %s', () => { test('t', () => { expect(1).toBe(1); }); });\n",
    )]);
    assert_eq!(code, Some(ExitCode::OperationalError.code()), "{nested}");
    assert!(nested.contains("statically empty"), "{nested}");
}

/// One ordinary file with nothing extracted keeps the `globals` advice: the empty table does not
/// explain it. A parse refusal points to its recorded exclusion; a partial read keeps advice.
#[test]
fn the_analyzer_distinguishes_empty_tables_unexplained_files_and_refusals() {
    let (_, mixed) = run_files(&[
        ("empty.test.ts", EMPTY_TABLE),
        ("plain.test.ts", "import { test } from 'vitest';\nfoo();\n"),
    ]);
    assert!(
        mixed.contains("--globals") && !mixed.contains("statically empty"),
        "{mixed}"
    );
    let (_, broken) = run_files(&[(
        "bad.test.ts",
        "import { test, expect } from 'vitest';\n\
             test.each([])('x %s', (v) => { expect(v).toBe(1); });\nconst = ;\n",
    )]);
    assert!(
        broken.contains("recorded analysis exclusions")
            && broken.contains("parse-error")
            && !broken.contains("--globals")
            && !broken.contains("statically empty"),
        "{broken}"
    );
    // A suite whose children are not read (an ambient `it` without `globals`) is a declaration
    // the table does not explain: the run is a suite-only one.
    let (_, ambient) = run_files(&[(
        "ambient.test.ts",
        "import { test, describe } from 'vitest';\n\
             test.each([])('never %s', () => {});\n\
             describe('d', () => { it('x', () => { expect(1).toBe(1); }); });\n",
    )]);
    assert!(
        ambient.contains("only suite containers") && !ambient.contains("statically empty"),
        "{ambient}"
    );
    // A direct `eval` is a refusal of its own, so the empty table is not all the file holds.
    let (_, refused) = run_files(&[(
        "eval.test.ts",
        "import { test, expect } from 'vitest';\n\
             test.each([])('x %s', (v) => { expect(v).toBe(1); });\neval('1');\n",
    )]);
    assert!(
        refused.contains("--globals")
            && !refused.contains("recorded analysis exclusions")
            && !refused.contains("statically empty"),
        "{refused}"
    );
}

/// A file that only registers suites is a retained container, not a test that runs; a suite
/// with a test inside gives no zero-work message at all.
#[test]
fn the_analyzer_tells_a_suite_only_run_from_an_empty_one() {
    let (code, stderr) = run_files(&[(
        "suite.test.ts",
        "import { describe } from 'vitest';\ndescribe('container', () => {});\n",
    )]);
    assert_eq!(code, Some(ExitCode::OperationalError.code()), "{stderr}");
    assert!(stderr.contains("only suite containers"), "{stderr}");
    let (code, stderr) = run_files(&[(
        "suite.test.ts",
        "import { describe, test, expect } from 'vitest';\n\
             describe('s', () => { test('t', () => { expect(1).toBe(1); }); });\n",
    )]);
    assert_eq!(code, Some(ExitCode::Success.code()), "{stderr}");
    assert!(!stderr.contains("extracted"), "{stderr}");
}

// -- The "extracted no tests" guard's *advice* must -----
// -- name a statically empty `.each`/`.for` table when that is the actual cause, instead of --
// -- always blaming `test.globals` -- but the guard itself must keep firing (`incomplete`     -
// -- stays `true`), since Vitest itself refuses such a file ("No test suite found in file").  -

/// Regression fixture for CLI reporting: statically empty each table explains zero tests
/// without blaming globals.
#[test]
fn statically_empty_each_table_explains_zero_tests_without_blaming_globals() {
    // The exact reproduction from the review: `test.each([])` statically proves zero rows,
    // so extraction correctly contributes nothing for this file -- but Vitest's own verdict on
    // it is still a failure, not a clean pass, so `incomplete` staying `true` is correct. What
    // was wrong before this fix was the *message*: it blamed `test.globals` and recommended
    // `--globals`, which cannot do anything here.
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(
        directory.path().join("empty.test.ts"),
        r#"
                import { test, expect } from 'vitest';
                test.each([])('never runs %s', (value) => {
                    expect(value).toBeDefined();
                });
            "#,
    )
    .unwrap();

    let (stderr, report) = run_json_with_stderr(directory.path(), ExitCode::OperationalError);
    assert!(
        !stderr.contains("--globals"),
        "a statically empty `.each` table has nothing to do with `globals`; that advice must \
             not be shown here: {stderr}"
    );
    assert!(
        stderr.contains("No test suite found in file") && stderr.contains("empty.test.ts"),
        "the message must name the empty-table cause and the file it applies to: {stderr}"
    );

    assert_eq!(report["testsAnalyzed"], 0, "{report:#?}");
    assert_eq!(
        report["incomplete"], true,
        "matches Vitest's own verdict on this file -- this is not a clean run: {report:#?}"
    );
}

/// A partial exclusion does not explain an ambient declaration's missing binding.
#[test]
fn partial_exclusions_keep_globals_advice_for_ambient_tests() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(
        directory.path().join("ambient.test.ts"),
        "eval('1');\ntest('ambient', () => { expect(1).toBe(1); });\n",
    )
    .unwrap();
    let (stderr, report) = run_json_with_stderr(directory.path(), ExitCode::OperationalError);
    assert_eq!(report["testsAnalyzed"], 0, "{report:#?}");
    assert_eq!(report["filesAnalyzed"], 1);
    assert_eq!(report["excludedFiles"].as_array().unwrap().len(), 1);
    assert_eq!(report["excludedFiles"][0]["reason"], "unresolved-context");
    assert!(stderr.contains("--globals"), "{stderr}");
    assert!(!stderr.contains("recorded analysis exclusions"), "{stderr}");

    let report = run_json(directory.path(), &["--globals"]);
    assert_eq!(report["testsAnalyzed"], 1, "{report:#?}");
    assert_eq!(report["findings"].as_array().unwrap().len(), 0);
    assert_eq!(report["excludedFiles"].as_array().unwrap().len(), 1);
    assert_eq!(report["excludedFiles"][0]["testsTotal"], 1);
    assert_eq!(report["excludedFiles"][0]["testsExcluded"], 1);
    assert_eq!(report["incomplete"], true);
}

/// Regression fixture for CLI reporting: imported but empty file is an independent
/// operational failure.
#[test]
fn imported_but_empty_file_is_an_independent_operational_failure() {
    // Kept independent of the ambient-globals fixture so this ordinary supported-import case
    // owns its exit-code contract.
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(
        directory.path().join("imported-empty.test.ts"),
        "import { test } from 'vitest';\n",
    )
    .unwrap();

    let (stderr, report) = run_json_with_stderr(directory.path(), ExitCode::OperationalError);
    assert!(
        stderr.contains("discovered 1 test file(s) but extracted no tests"),
        "the imported-but-empty file must reach extraction, not collapse into the empty-root \
             case: {stderr}"
    );
    assert!(
        stderr.contains("The analyzer extracted no tests"),
        "the diagnostic must state the observed outcome: {stderr}"
    );
    assert_eq!(report["testsAnalyzed"], 0, "{report:#?}");
    assert_eq!(report["incomplete"], true, "{report:#?}");
}

/// Identical hook body views do not erase distinct lifecycle phases.
#[test]
fn a_before_each_and_an_after_each_with_identical_bodies_stay_distinguishable_by_kind() {
    let directory = single_file_project(
        "hooks.test.ts",
        BEFORE_EACH_AND_AFTER_EACH_WITH_IDENTICAL_BODIES,
    );
    let root = directory.path();

    let lines = run_jsonl(root, &["--reporters", "jsonl", "--emit-test-fingerprints"]);
    let hooks = records_of(&lines, "hook");
    assert_eq!(
        hooks.len(),
        2,
        "one record per hook declaration: {lines:#?}"
    );
    let before = hooks
        .iter()
        .find(|record| record["kind"] == "beforeEach")
        .expect("a beforeEach record");
    let after = hooks
        .iter()
        .find(|record| record["kind"] == "afterEach")
        .expect("an afterEach record");

    assert_eq!(
        record_view(before, "alpha"),
        record_view(after, "alpha"),
        "the bodies are byte-identical"
    );
    assert_eq!(
        record_view(before, "structural"),
        record_view(after, "structural")
    );
    assert_eq!(
        record_view(before, "behavior"),
        record_view(after, "behavior")
    );
    assert_ne!(
        before["kind"], after["kind"],
        "a beforeEach and an afterEach with byte-identical bodies must remain \
             distinguishable by `kind` -- a record that could not tell them apart would let a \
             consumer treat them as the same claim `redundant-hook` would never make: \
             {before} / {after}"
    );
}

/// R16 (S2): a run that discovered NO files must be incomplete with a named cause. Before
/// the fix, the `nothing_read` guard was only reached when files were discovered but yielded
/// nothing (`tests.is_empty() && !discovered.files.is_empty()`); zero discovered files
/// cleared every flag and a JSON consumer read a clean, complete pass over nothing -- the
/// regression where no work is performed but the gate passes.
#[test]
fn a_run_that_discovered_no_files_is_incomplete_with_a_named_cause() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("vitest.config.ts"),
        "export default defineConfig({ test: { include: ['nothing/here/**/*.test.ts'] } });",
    )
    .unwrap();
    let prefix = dir.path().join("report");
    let prefix_arg = prefix.to_string_lossy().into_owned();
    let (code, _, stderr) = run_cli(
        dir.path(),
        &["--reporters", "json", "--output", &prefix_arg],
    );
    assert_eq!(code, Some(ExitCode::OperationalError.code()), "{stderr}");
    let report = read_json_report(&prefix);
    assert_eq!(report["incomplete"], serde_json::json!(true));
    assert_eq!(
        report["incompleteCauses"]["nothingRead"],
        serde_json::json!(true),
        "the cause flag must name WHY the run measured nothing: {}",
        report["incompleteCauses"]
    );
}

/// T5: discovering a test-shaped file is not evidence that any Vitest declaration was
/// measured. Competing-runner files are the sharp control: they must remain excluded, and a
/// corpus containing only them must fail operationally instead of reporting a clean exit.
#[test]
fn discovered_but_unextracted_files_exit_operationally() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("native.test.ts"),
        "import { describe, it } from 'node:test';\n\
             describe('native suite', () => { it('native case', () => {}); });",
    )
    .unwrap();
    let prefix = dir.path().join("report");
    let prefix_arg = prefix.to_string_lossy().into_owned();
    let (code, _, stderr) = run_cli(
        dir.path(),
        &["--reporters", "json", "--output", &prefix_arg],
    );

    assert_eq!(code, Some(ExitCode::OperationalError.code()), "{stderr}");
    assert!(stderr.contains("discovered 1 test file(s) but extracted no tests"));
    let report = read_json_report(&prefix);
    assert_eq!(report["testsAnalyzed"], serde_json::json!(0));
    assert_eq!(
        report["incompleteCauses"]["nothingRead"],
        serde_json::json!(true)
    );
}

/// A suite container is retained for `duplicate-suite`, but it is not an executable test and
/// must not turn an empty measurement into a clean quality result.
#[test]
fn suite_only_files_exit_operationally() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("suite-only.test.ts"),
        "import { describe } from 'vitest';\n\
             describe('container without children', () => {});",
    )
    .unwrap();
    let prefix = dir.path().join("report");
    let prefix_arg = prefix.to_string_lossy().into_owned();
    let (code, _, stderr) = run_cli(
        dir.path(),
        &["--reporters", "json", "--output", &prefix_arg],
    );

    assert_eq!(code, Some(ExitCode::OperationalError.code()), "{stderr}");
    assert!(
        stderr.contains("only suite containers and no executable tests"),
        "the diagnostic must distinguish a retained container from a test that runs: {stderr}"
    );
    let report = read_json_report(&prefix);
    assert_eq!(report["testsAnalyzed"], serde_json::json!(0));
    assert_eq!(
        report["incompleteCauses"]["nothingRead"],
        serde_json::json!(true)
    );
}

/// Negative control for the suite-only case: the same container with one executable child is
/// a real one-test corpus and must retain the ordinary clean exit.
#[test]
fn a_suite_with_an_executable_child_is_analyzed() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("suite-with-child.test.ts"),
        "import { describe, test } from 'vitest';\n\
             describe('container', () => { test('child', () => {}); });",
    )
    .unwrap();
    let prefix = dir.path().join("report");
    let prefix_arg = prefix.to_string_lossy().into_owned();
    let (code, _, stderr) = run_cli(
        dir.path(),
        &["--reporters", "json", "--output", &prefix_arg],
    );

    assert_eq!(code, Some(ExitCode::Success.code()), "{stderr}");
    let report = read_json_report(&prefix);
    assert_eq!(report["testsAnalyzed"], serde_json::json!(1));
    assert_eq!(
        report["incompleteCauses"]["nothingRead"],
        serde_json::json!(false)
    );
}
