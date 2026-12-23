//! records contracts for the process-level CLI contracts.
use super::*;

/// Recorded exclusions explain zero extraction without speculative binding advice.
#[test]
fn zero_extraction_with_recorded_refusals_uses_reported_reasons() {
    for count in [1, 2] {
        let directory = tempfile::tempdir().unwrap();
        for index in 0..count {
            std::fs::write(
                directory.path().join(format!("broken-{index}.test.ts")),
                "import { test } from 'vitest';\nconst = ;\n",
            )
            .unwrap();
        }
        let (stderr, report) = run_json_with_stderr(directory.path(), ExitCode::OperationalError);
        assert_eq!(report["testsAnalyzed"], 0, "{report:#?}");
        assert_eq!(report["filesAnalyzed"], count, "{report:#?}");
        assert_eq!(report["incomplete"], true, "{report:#?}");
        let excluded = report["excludedFiles"].as_array().unwrap();
        assert_eq!(excluded.len(), count, "{report:#?}");
        for entry in excluded {
            assert_eq!(entry["reason"], "parse-error", "{entry:#?}");
            assert_eq!(entry["testsTotal"], 0, "{entry:#?}");
            assert_eq!(entry["testsExcluded"], 0, "{entry:#?}");
        }
        assert!(stderr.contains("recorded analysis exclusions"), "{stderr}");
        assert!(stderr.contains("parse-error"), "{stderr}");
        assert!(!stderr.contains("--globals"), "{stderr}");
        assert!(!stderr.contains("unplugin-auto-import"), "{stderr}");
    }
}

/// A row title refused only because its file's Vitest major is not supported yet is marked
/// on the owned test record; a Vitest 4 file and a title every major renders alike are not.
#[test]
fn owned_records_mark_titles_unsupported_on_the_files_major() {
    let on = |vitest: &str, lines: &[u64]| {
        lines
            .iter()
            .map(|&line| (line, vitest.to_owned()))
            .collect::<std::collections::BTreeSet<_>>()
    };
    assert_eq!(
        unsupported_titles("titles-vitest3"),
        on("3", &[16, 24, 38, 42, 46, 50, 54])
    );
    assert_eq!(unsupported_titles("titles-vitest4"), on("4", &[]));
    assert_eq!(
        unsupported_titles("titles-major-unknown"),
        on("unknown", &[6, 11, 16, 24, 28, 38, 42, 46, 50, 54])
    );
    // An enclosing table suite's refused title marks the tests inside it.
    let root = single_file_project(
        "s.test.ts",
        "import { describe, expect, test } from 'vitest'\n\
             describe.each([['abc']])('over %s %s', (v) => {\n\
               test('inner', () => { expect(v).toHaveLength(3) })\n\
             })\n\
             describe.each([['abc']])('fine %s', (v) => {\n\
               test('inner', () => { expect(v).toHaveLength(3) })\n\
             })\n",
    );
    std::fs::write(
        root.path().join("package.json"),
        r#"{"devDependencies":{"vitest":"3.2.7"}}"#,
    )
    .unwrap();
    let lines = run_jsonl(
        root.path(),
        &["--reporters", "jsonl", "--emit-test-fingerprints"],
    );
    let tests = records_of(&lines, "test");
    assert_eq!(tests.len(), 2);
    assert_eq!(tests[0]["line"], 3);
    assert_eq!(tests[0]["unsupported"]["vitest"], "3");
    assert_eq!(tests[1]["line"], 6);
    assert!(tests[1]["unsupported"].is_null());
}

/// Literal-only differences vary the exact body view while preserving the shaped view.
#[test]
fn two_tests_differing_only_in_a_literal_share_structural_and_differ_in_alpha() {
    let directory = single_file_project("math.test.ts", LITERAL_ONLY_DIFFERENCE);
    let root = directory.path();

    let lines = run_jsonl(root, &["--reporters", "jsonl", "--emit-test-fingerprints"]);
    let first = record_titled(&lines, "adds one and one");
    let second = record_titled(&lines, "adds one and two");

    assert_eq!(
        record_view(first, "structural"),
        record_view(second, "structural"),
        "literal values are collapsed to their kind in `structural`, so a pair differing \
             only in literals must share it: {first} / {second}"
    );
    assert_ne!(
        record_view(first, "alpha"),
        record_view(second, "alpha"),
        "`alpha` preserves literal values, so this pair must differ in it -- if it does not, \
             `alpha` and `structural` are the same field and a consumer cannot tell a \
             literal-only difference from no difference at all"
    );
    assert_eq!(
        record_view(first, "contextKey"),
        record_view(second, "contextKey"),
        "the pair shares a file, its imports, and its (empty) hook chain"
    );
    assert_eq!(
        record_view(first, "modifierKey"),
        record_view(second, "modifierKey")
    );
    if first["engine"] == "owned" {
        assert_eq!(first["comparable"], true);
    } else {
        assert_eq!(first["trivial"], false);
    }
}

/// Different hook contexts remain visible independently of identical callback bodies.
#[test]
fn two_tests_differing_only_in_a_before_each_share_alpha_and_differ_in_context_key() {
    let directory = single_file_project("machine.test.ts", CONTEXT_ONLY_DIFFERENCE);
    let root = directory.path();

    let lines = run_jsonl(root, &["--reporters", "jsonl", "--emit-test-fingerprints"]);
    let with_setup = record_titled(&lines, "with setup > computes");
    let without_setup = record_titled(&lines, "without setup > computes");

    assert_eq!(
        record_view(with_setup, "alpha"),
        record_view(without_setup, "alpha"),
        "the two bodies are byte-identical: {with_setup} / {without_setup}"
    );
    assert_eq!(
        record_view(with_setup, "structural"),
        record_view(without_setup, "structural")
    );
    assert_eq!(
        record_view(with_setup, "behavior"),
        record_view(without_setup, "behavior")
    );
    assert_ne!(
        record_view(with_setup, "contextKey"),
        record_view(without_setup, "contextKey"),
        "one runs under a `beforeEach` and the other does not; a `contextKey` that could not \
             tell them apart would make an `isolates=context` claim uncheckable, which is the \
             entire reason this field is published"
    );

    // And the analyzer agrees with the records: differing contexts are not a duplicate.
    assert!(
        records_of(&lines, "finding")
            .iter()
            .all(|finding| finding["rule"] != "duplicate-test"),
        "a differing hook chain must suppress `duplicate-test`: {lines:#?}"
    );
}

#[test]
fn tests_that_appear_in_no_finding_still_get_a_record() {
    let (lines, summary) =
        fingerprint_stream_and_summary("machine.test.ts", CONTEXT_ONLY_DIFFERENCE);
    assert_eq!(
        summary["recordCount"], 0,
        "this corpus is deliberately finding-free: {lines:#?}"
    );
    assert_eq!(
        records_of(&lines, "test").len(),
        2,
        "both tests appear in no finding, which is exactly when a consumer has no other way \
             to learn anything about them: {lines:#?}"
    );
}

#[test]
fn record_count_matches_tests_analyzed_and_every_record_precedes_every_finding() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    // Two files, one with findings and one without, plus a `describe` container that must
    // NOT get a record -- `tests_analyzed` counts executable declarations only, and a
    // consumer comparing the two numbers would be misled by a suite record.
    std::fs::write(root.join("math.test.ts"), LITERAL_ONLY_DIFFERENCE).unwrap();
    std::fs::write(root.join("machine.test.ts"), CONTEXT_ONLY_DIFFERENCE).unwrap();

    let lines = run_jsonl(root, &["--reporters", "jsonl", "--emit-test-fingerprints"]);
    let summary = lines.last().unwrap();
    assert_eq!(
        records_of(&lines, "test").len(),
        summary["testsAnalyzed"].as_u64().unwrap() as usize,
        "one record per analyzed test is the whole contract; a count that disagrees with the \
             summary in the same stream makes it uncheckable: {lines:#?}"
    );

    let last_test = lines.iter().rposition(|line| line["type"] == "test");
    let first_finding = lines.iter().position(|line| line["type"] == "finding");
    assert!(
        !records_of(&lines, "finding").is_empty(),
        "this corpus must produce at least one finding for the ordering claim to mean \
             something: {lines:#?}"
    );
    assert!(
        last_test < first_finding,
        "every test record must precede every finding: {lines:#?}"
    );

    // Order is a property of the code, not of the filesystem walk.
    let again = run_jsonl(root, &["--reporters", "jsonl", "--emit-test-fingerprints"]);
    assert_eq!(lines, again, "the stream must be deterministic across runs");
}

/// Published comparability follows the selected engine's recorded exclusion outcome.
#[test]
fn a_record_for_an_unresolved_test_carries_comparable_false_and_a_resolved_one_carries_true() {
    let directory = single_file_project("mixed.test.ts", one_refused_record_source());
    let root = directory.path();

    let lines = run_jsonl(root, &["--reporters", "jsonl", "--emit-test-fingerprints"]);
    let unresolved = record_titled(&lines, "unresolved case");
    let resolved = record_titled(&lines, "resolved case");

    assert_eq!(
        unresolved["comparable"], false,
        "the selected engine excludes this declaration, so the record must not claim \
             comparison eligibility: {unresolved}"
    );
    assert_eq!(
        resolved["comparable"], true,
        "an ordinary test with no unresolved ambient fact must be marked comparable: {resolved}"
    );
}

#[test]
fn the_count_of_non_comparable_records_matches_summary_unresolved_tests() {
    let (lines, summary) =
        fingerprint_stream_and_summary("mixed.test.ts", one_refused_record_source());

    let non_comparable = records_of(&lines, "test")
        .into_iter()
        .filter(|record| record["comparable"] == false)
        .count();
    assert_eq!(
        non_comparable as u64,
        summary["unresolvedTests"].as_u64().unwrap(),
        "a consumer counting `comparable: false` records must land on exactly the summary's \
             `unresolvedTests`, or the two surfaces disagree about how many tests were excluded \
             from comparison: {lines:#?}"
    );
    assert_eq!(
        non_comparable, 1,
        "sanity check that this corpus actually exercises one unresolved test: {lines:#?}"
    );
}

/// Removing every optional diagnostic record restores the ordinary stream exactly.
#[test]
fn the_flag_is_purely_additive_to_the_stream_it_joins() {
    let ((code_off, stdout_off), (code_on, stdout_on)) =
        jsonl_with_and_without("--emit-test-fingerprints");

    assert!(
        !stdout_off.contains("\"type\":\"test\""),
        "the default stream must not carry a record kind nobody asked for: {stdout_off}"
    );
    let on_without_records: String = stdout_on
        .lines()
        .filter(|line| {
            let value: serde_json::Value = serde_json::from_str(line).unwrap();
            !matches!(value["type"].as_str(), Some("test" | "hook" | "site"))
        })
        .map(|line| format!("{line}\n"))
        .collect();
    assert_eq!(
        on_without_records, stdout_off,
        "with the test records removed, the flagged stream must be byte-identical to the \
             default one -- the flag adds records, it never edits, reorders, or renumbers the \
             ones that were already there"
    );
    assert_eq!(
        code_on, code_off,
        "an output flag must not move the exit code"
    );
}

#[test]
fn the_flag_without_a_jsonl_reporter_is_rejected_rather_than_silently_ignored() {
    let directory = single_file_project("math.test.ts", LITERAL_ONLY_DIFFERENCE);
    let root = directory.path();

    for reporters in [
        vec!["--emit-test-fingerprints"],
        vec!["--reporters", "terminal", "--emit-test-fingerprints"],
        vec!["--reporters", "json", "--emit-test-fingerprints"],
    ] {
        let (code, stdout, stderr) = run_cli(root, &reporters);
        assert_eq!(
            code,
            Some(ExitCode::OperationalError.code()),
            "`--emit-test-fingerprints` with no `jsonl` reporter has nowhere to put its \
                 records; producing none of them and exiting 0 is the silent-success failure \
                 this project refuses. args={reporters:?} stdout={stdout} stderr={stderr}"
        );
        assert!(
            stderr.contains("--emit-test-fingerprints"),
            "the message must name the flag that was rejected: {stderr}"
        );
    }
}
