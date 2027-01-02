//! Owned exclusion scenarios.
use super::*;

/// An inert (`.skip`/`.todo`) participant is marked and named the way the default rule names it.
#[test]
pub(super) fn the_analyzer_marks_inert_participants() {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "s.test.ts",
        "import { test, expect } from 'vitest';\ntest.skip('lazy', () => { expect(1).toBe(1); });\ntest('keen', () => { expect(1).toBe(1); });\n",
    );
    let run = analyze(directory.path(), &[]);
    let findings = run.json["findings"].as_array().unwrap();
    assert_eq!(findings.len(), 1, "{}", run.jsonl_text);
    assert_eq!(findings[0]["inert"], serde_json::json!([true, false]));
    assert!(
        findings[0]["message"]
            .as_str()
            .unwrap()
            .contains("inert (skip/todo) participant(s), still counted as duplicates: lazy"),
        "{}",
        findings[0]["message"]
    );
}

/// An inline suppression directive suppresses a finding like any other: it is a
/// claim about a file's findings, not about how its tests were read.
#[test]
pub(super) fn an_inline_suppression_suppresses_a_finding() {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "s.test.ts",
        "import { test, expect } from 'vitest';\n// vitest-dedup-disable-next-line the pair is intentional\ntest('one', () => { expect(1).toBe(1); });\ntest('two', () => { expect(1).toBe(1); });\n",
    );
    let run = analyze(directory.path(), &[]);
    assert_eq!(
        run.json["findings"],
        serde_json::json!([]),
        "{}",
        run.json_text
    );
    assert_eq!(run.json["modes"]["suppressionsApplied"], 1);
}

/// A suppression sits above where the declaration starts, also when Vitest places the test on a
/// later line: a multi-line table's location is the call, the way the default engine reports it.
#[test]
pub(super) fn an_inline_suppression_above_a_multi_line_table_suppresses_a_finding() {
    let directory = tempfile::tempdir().unwrap();
    let table = |title: &str| {
        format!("test.each([\n  [1, 2],\n  [3, 4],\n])('{title} %i %i', (a, b) => {{ expect(a + b).toBeGreaterThan(0); }});\n")
    };
    let source = |comment: &str| {
        format!(
            "import {{ test, expect }} from 'vitest';\n{comment}{}{}",
            table("one"),
            table("two")
        )
    };
    write(directory.path(), "s.test.ts", source(""));
    let run = analyze(directory.path(), &[]);
    let findings = run.json["findings"].as_array().unwrap();
    assert_eq!(findings.len(), 1, "{}", run.json_text);
    assert_eq!(
        findings[0]["locations"][0]["line"], 2,
        "the location is the declaration's first line: {}",
        run.json_text
    );
    write(
        directory.path(),
        "s.test.ts",
        source("// vitest-dedup-disable-next-line the tables are intentional\n"),
    );
    let run = analyze(directory.path(), &[]);
    assert_eq!(
        run.json["findings"],
        serde_json::json!([]),
        "{}",
        run.json_text
    );
    assert_eq!(run.json["modes"]["suppressionsApplied"], 1);
}

/// Reference baselines require a repository before any analysis or report is emitted.
#[test]
pub(super) fn the_analyzer_requires_git_for_reference_baselines() {
    let directory = tempfile::tempdir().unwrap();
    write(directory.path(), "clean.test.ts", CLEAN);
    let flags = ["--baseline-from-ref", "HEAD"];
    let output = assert_cmd::Command::cargo_bin("vitest-dedup")
        .unwrap()
        .arg(directory.path())
        .args(["--reporters", "json,jsonl", "--no-metrics"])
        .args(flags)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{flags:?}: {stderr}");
    assert!(
        stderr.contains("requires a Git repository"),
        "{flags:?}: {stderr}"
    );
    assert!(output.stdout.is_empty(), "{flags:?}");
}

/// The owned depth cutoff identifies the first refused module and preserves the independent
/// duplicate finding, exclusion population and stable reason code in both machine reports.
#[test]
pub(super) fn an_import_cut_names_its_bound_module_and_work() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/recall/import-depth-cut");
    let run = analyze(&fixture, &[]);
    assert_listed(
        &run,
        &[Expect {
            path: "deep.test.ts",
            reason: "helper-export-unreadable",
            others: &[],
            excluded: 2,
            total: 2,
        }],
    );
    let entry = &run.json["excludedFiles"][0];
    assert_eq!(
        entry["detail"],
        "import analysis reached its depth limit at m32.ts (depth 33, 32 analyses, 942 source bytes), so imported effects and registrations are unknown"
    );
    assert_eq!(run.json["testsAnalyzed"], 4);
    assert_eq!(run.json["unresolvedTests"], 2);
    assert_eq!(run.json["findings"].as_array().unwrap().len(), 1);
    assert_eq!(
        run.json["findings"][0]["titles"],
        serde_json::json!(["independent first", "independent second"])
    );
}

/// A clean project lists nothing and writes no excluded-file record.
#[test]
pub(super) fn a_clean_project_lists_nothing_and_emits_no_record() {
    let directory = tempfile::tempdir().unwrap();
    write(directory.path(), "clean.test.ts", CLEAN);
    let run = analyze(directory.path(), &[]);
    assert_eq!(run.json["testsAnalyzed"], 1);
    assert_eq!(run.json["filesAnalyzed"], 1);
    assert_eq!(run.json["excludedFiles"], serde_json::json!([]));
    assert_eq!(
        run.json["exclusions"],
        serde_json::json!({"files": 0, "tests": 0, "omitted": 0, "reasons": []})
    );
    assert_eq!(run.jsonl.len(), 1);
    assert_eq!(run.jsonl[0]["type"], "summary");
    assert_eq!(run.jsonl[0]["testsAnalyzed"], 1);
    assert!(
        !run.stderr
            .contains("excluded from comparison in whole or in part"),
        "{}",
        run.stderr
    );
}

/// Empty and todo tests neither clear nor create a blind file. A comparable pair clears it.
#[test]
pub(super) fn blind_files_ignore_bodyless_tests() {
    let root =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/oracle/runner-constructor-refusal");
    let run = analyze(&root, &[]);
    let summary = run.jsonl.last().unwrap();
    assert_eq!(summary["type"], "summary");
    for report in [&run.json, summary] {
        assert_eq!(report["testsAnalyzed"], 13);
        assert_eq!(report["unresolvedTests"], 4);
        assert_eq!(report["blindFiles"], 3);
    }
    let expected = [
        ("constructor.test.ts", 1, true),
        ("mixed-empty.test.ts", 2, true),
        ("mixed-live.test.ts", 4, false),
        ("mixed-todo.test.ts", 2, true),
    ];
    let json = run.json["excludedFiles"].as_array().unwrap();
    let jsonl: Vec<_> = run
        .jsonl
        .iter()
        .filter(|record| record["type"] == "excluded-file")
        .collect();
    assert_eq!(json.len(), expected.len());
    assert_eq!(jsonl.len(), expected.len());
    for ((file, record), (path, total, blind)) in json.iter().zip(jsonl).zip(expected) {
        for entry in [file, record] {
            assert_eq!(entry["path"], path);
            assert_eq!(entry["reason"], "registered-elsewhere");
            assert_eq!(entry["testsTotal"], total);
            assert_eq!(entry["testsExcluded"], 1);
            assert_eq!(entry["everyTestExcluded"], blind);
        }
    }
    assert_live_file_retained(&run);
}

/// More excluded files than the terminal cap are all listed in json and jsonl.
#[test]
pub(super) fn more_excluded_files_than_the_terminal_cap_are_all_listed_in_the_reports() {
    let directory = tempfile::tempdir().unwrap();
    write(directory.path(), "clean.test.ts", CLEAN);
    for index in 0..25 {
        write(directory.path(), &format!("dyn{index:02}.test.ts"), DYNAMIC);
    }
    let run = analyze(directory.path(), &[]);
    let listed = run.json["excludedFiles"].as_array().unwrap();
    assert_eq!(listed.len(), 25);
    assert_eq!(
        run.jsonl
            .iter()
            .filter(|r| r["type"] == "excluded-file")
            .count(),
        25
    );
    // Sorted by path.
    let paths: Vec<&str> = listed.iter().map(|e| e["path"].as_str().unwrap()).collect();
    let mut sorted = paths.clone();
    sorted.sort_unstable();
    assert_eq!(paths, sorted);
    // The terminal keeps its cap, says how many it left out, and counts every file in the
    // histogram.
    assert!(
        run.stderr
            .contains("no comparable test bodies in 25 file(s) with excluded tests"),
        "{}",
        run.stderr
    );
    assert_eq!(
        run.stderr
            .lines()
            .filter(|l| l.starts_with("  dyn"))
            .count(),
        10,
        "{}",
        run.stderr
    );
    assert!(run.stderr.contains("... and 15 more"), "{}", run.stderr);
    let histogram = run
        .stderr
        .lines()
        .find(|l| l.trim_start().starts_with("unresolved-context"))
        .unwrap();
    assert!(
        histogram.contains("25 file(s)") && histogram.contains("25 test(s)"),
        "{histogram}"
    );
}

/// A comparable pair clears its file while both blind bodyless variants remain listed.
fn assert_live_file_retained(run: &Run) {
    assert!(run.json["findings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|finding| {
            let locations = finding["locations"].as_array().unwrap();
            finding["rule"] == "duplicate-test"
                && locations.len() == 2
                && locations
                    .iter()
                    .all(|location| location["path"] == "mixed-live.test.ts")
        }));
    assert!(run
        .stderr
        .contains("no comparable test bodies in 3 file(s)"));
    assert!(run.stderr.contains("  mixed-empty.test.ts (1 test(s))"));
    assert!(run.stderr.contains("  mixed-todo.test.ts (1 test(s))"));
    assert!(!run.stderr.contains("  mixed-live.test.ts (1 test(s))"));
}
