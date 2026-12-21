//! record support for the process-level CLI contracts.
use super::*;

/// The additive-flag comparison the two stream-riding flags each get pinned by: one
/// one-file corpus, run with and without `flag`, keeping stdout and exit code of both --
/// everything an "adds records, edits nothing" assertion needs.
pub(super) fn jsonl_with_and_without(flag: &str) -> ((Option<i32>, String), (Option<i32>, String)) {
    let root = single_file_project("math.test.ts", LITERAL_ONLY_DIFFERENCE);
    let (code, stdout, _) = run_cli(root.path(), &["--reporters", "jsonl"]);
    let (flagged_code, flagged_stdout, _) = run_cli(root.path(), &["--reporters", "jsonl", flag]);
    ((code, stdout), (flagged_code, flagged_stdout))
}

/// The `--emit-test-fingerprints` stream over one fixture file plus its guaranteed-final
/// summary record: the opening shape of every stream test that reads the summary.
pub(super) fn fingerprint_stream_and_summary(
    file: &str,
    contents: &str,
) -> (Vec<serde_json::Value>, serde_json::Value) {
    let lines = run_jsonl(
        single_file_project(file, contents).path(),
        &["--reporters", "jsonl", "--emit-test-fingerprints"],
    );
    let summary = lines.last().expect("a summary line is always last").clone();
    assert_eq!(summary["type"], "summary");
    (lines, summary)
}

/// Borrow records matching the requested JSONL type.
pub(super) fn records_of<'a>(
    lines: &'a [serde_json::Value],
    kind: &str,
) -> Vec<&'a serde_json::Value> {
    lines
        .iter()
        .filter(|line| line["type"] == kind)
        .collect::<Vec<_>>()
}

/// Collect refused title rows from the owned major fixture, retaining its population check.
pub(super) fn unsupported_titles(fixture: &str) -> std::collections::BTreeSet<(u64, String)> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures/recall")
        .join(fixture);
    let lines = run_jsonl(&root, &["--reporters", "jsonl", "--emit-test-fingerprints"]);
    let tests = records_of(&lines, "test");
    assert_eq!(
        tests.len(),
        29,
        "{fixture}: every collected test has a record"
    );
    tests
        .into_iter()
        .filter(|record| !record["unsupported"].is_null())
        .map(|record| {
            assert_eq!(record["unsupported"]["feature"], "title-rendering");
            (
                record["line"].as_u64().unwrap(),
                record["unsupported"]["vitest"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

/// The record for the test whose full title is `title`, which must be unique in the run.
pub(super) fn record_titled<'a>(
    lines: &'a [serde_json::Value],
    title: &str,
) -> &'a serde_json::Value {
    let matches = records_of(lines, "test")
        .into_iter()
        .filter(|record| record["title"] == title)
        .collect::<Vec<_>>();
    assert_eq!(
        matches.len(),
        1,
        "expected exactly one test record titled {title:?}, got {matches:#?}"
    );
    matches[0]
}

/// Read a dimension from the selected engine's explicit diagnostic contract.
pub(super) fn record_view<'a>(record: &'a serde_json::Value, field: &str) -> &'a serde_json::Value {
    let value = if record["engine"] == "owned" {
        let view = match field {
            "alpha" => "body",
            "structural" => "shape",
            "behavior" => "trace",
            "contextKey" => "context",
            "modifierKey" => "modifiers",
            _ => panic!("unknown diagnostic dimension"),
        };
        &record["views"][view]
    } else {
        &record[field]
    };
    assert!(
        value.is_string(),
        "the requested dimension must be proved: {record}"
    );
    value
}

/// Two tests that differ in exactly one literal. `structural` collapses literal values to
/// their kind, `alpha` keeps them, so this pair is the one that pins the difference between
/// those two fields being real and both being the same hash under another name.
pub(super) const LITERAL_ONLY_DIFFERENCE: &str = r#"
        import { test, expect } from 'vitest';
        import { add } from './math';

        test('adds one and one', () => {
            expect(add(1, 1)).toBe(2);
        });

        test('adds one and two', () => {
            expect(add(1, 2)).toBe(3);
        });
    "#;

/// Two byte-identical bodies under different hook chains. The claim a source-level gate can
/// only approximate -- "these differ in context and in nothing else" -- is a direct field
/// comparison here.
pub(super) const CONTEXT_ONLY_DIFFERENCE: &str = r#"
        import { test, describe, beforeEach, expect } from 'vitest';
        import { compute, reset } from './machine';

        describe('with setup', () => {
            beforeEach(() => {
                reset();
            });

            test('computes', () => {
                expect(compute()).toBe(3);
            });
        });

        describe('without setup', () => {
            test('computes', () => {
                expect(compute()).toBe(3);
            });
        });
    "#;

/// Select an input each engine actually excludes, rather than imposing legacy row policy.
pub(super) fn one_refused_record_source() -> &'static str {
    "import { test, expect } from 'vitest'; const shared = () => expect(1).toBe(2); test('unresolved case', shared); test('resolved case', () => expect(1).toBeLessThan(2));"
}
