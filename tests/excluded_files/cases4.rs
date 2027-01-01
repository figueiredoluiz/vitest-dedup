//! Owned exclusion scenarios.
use super::*;

/// A rule-local trace gap is reported without turning an otherwise complete run into an
/// incomplete one.
#[test]
pub(super) fn an_incomplete_trace_alone_keeps_the_run_complete() {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "trace.test.ts",
        "import { test, expect } from 'vitest';
test('partial', () => {
  class C { [key]() {} }
  new C();
});
test('complete', () => { expect(1).toBe(1); });
",
    );
    let run = analyze(directory.path(), &[]);
    assert_eq!(run.json["testsAnalyzed"], 2);
    assert_eq!(run.json["unresolvedTests"], 0);
    assert_eq!(run.json["incomplete"], false, "{:#}", run.json);
    assert_eq!(run.json["incompleteCauses"]["unresolvedContexts"], 0);
    assert_eq!(run.json["blindFiles"], 0);
    assert_eq!(run.json["excludedFiles"].as_array().unwrap().len(), 1);
    let entry = &run.json["excludedFiles"][0];
    assert_eq!(entry["path"], "trace.test.ts");
    assert_eq!(entry["reason"], "incomplete-trace");
    assert_eq!(entry["testsExcluded"], 0);
    assert_eq!(entry["testsTotal"], 2);
    assert_eq!(entry["everyTestExcluded"], false);
    let summary = run.jsonl.last().unwrap();
    assert_eq!(summary["type"], "summary");
    assert_eq!(summary["testsAnalyzed"], 2);
    assert_eq!(summary["unresolvedTests"], 0);
    assert_eq!(summary["incomplete"], false);
    assert_eq!(summary["incompleteCauses"]["unresolvedContexts"], 0);
}

/// Non-hoisted mocks affect dynamic imports at the point they run, so every test in their file is
/// visibly excluded instead of sharing a context the analyzer cannot model.
#[test]
pub(super) fn the_analyzer_excludes_non_hoisted_mock_files_and_fails_incomplete_gates() {
    let directory = tempfile::tempdir().unwrap();
    write(directory.path(), "clean.test.ts", CLEAN);
    write(
        directory.path(),
        "scoped.test.ts",
        "import { test, expect, vi } from 'vitest';\n\
         test('first', async () => {\n\
           vi.doMock('./dep', () => ({ value: 1 }));\n\
           const { value } = await import('./dep');\n\
           expect(value).toBe(1);\n\
         });\n\
         test('second', () => { expect(1).toBe(1); });\n",
    );
    write(directory.path(), "dep.ts", "export const value = 0;\n");
    let run = analyze(directory.path(), &[]);
    assert_eq!(run.json["testsAnalyzed"], 3);
    assert_eq!(run.json["unresolvedTests"], 2);
    assert!(run.json["findings"].as_array().unwrap().is_empty());
    assert_listed(
        &run,
        &[Expect {
            path: "scoped.test.ts",
            reason: "unresolved-context",
            others: &[],
            excluded: 2,
            total: 2,
        }],
    );

    let mut command = assert_cmd::Command::cargo_bin("vitest-dedup").unwrap();
    command
        .arg(directory.path())
        .arg("--fail-on-incomplete=reads")
        .assert()
        .code(2)
        .stderr(predicates::str::contains("could not be fully analyzed"));
}

/// Dynamic test names are unresolved context, not a clean pair with equal callback text.
#[test]
pub(super) fn the_analyzer_excludes_dynamic_titles() {
    let directory = tempfile::tempdir().unwrap();
    write(directory.path(), "clean.test.ts", CLEAN);
    write(
        directory.path(),
        "dynamic.test.ts",
        "import { test, expect } from 'vitest';\n\
         const suffix = Math.random();\n\
         test(`first ${suffix}`, () => { expect(1).toBe(1); });\n\
         test(`second ${suffix}`, () => { expect(1).toBe(1); });\n",
    );
    let run = analyze(directory.path(), &[]);
    assert_eq!(run.json["testsAnalyzed"], 3);
    assert_eq!(run.json["unresolvedTests"], 2);
    assert!(run.json["findings"].as_array().unwrap().is_empty());
    assert_listed(
        &run,
        &[Expect {
            path: "dynamic.test.ts",
            reason: "unresolved-context",
            others: &[],
            excluded: 2,
            total: 2,
        }],
    );
}

/// Static signed fixture values and unrelated helper imports retain ordinary comparison eligibility.
#[test]
pub(super) fn the_analyzer_keeps_signed_fixtures_and_unrelated_helper_imports_comparable() {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "signed.test.ts",
        "import { test as base, expect } from 'vitest';\n\
         const test = base.extend({ count: -1, nested: [-2] });\n\
         test('first', () => { expect(1).toBe(1); });\n\
         test('second', () => { expect(1).toBe(1); });\n",
    );
    write(
        directory.path(),
        "fixture.ts",
        "import { test as base } from 'vitest';\n\
         export const extended = base.extend({ db: makeDb() });\n\
         export const test = base;\n",
    );
    write(
        directory.path(),
        "token.test.ts",
        "import { test, expect } from 'vitest';\n\
         import { test as helperTest } from './fixture';\n\
         void helperTest;\n\
         test('third', () => { expect(1).toBe(1); });\n\
         test('fourth', () => { expect(1).toBe(1); });\n",
    );
    write(
        directory.path(),
        "destructured.test.ts",
        "import { test, expect, vi } from 'vitest';\n\
         const { helper = { doMock() {} } } = vi;\n\
         helper.doMock('./dep');\n\
         function unused() { return; test.extend({ db: makeDb() }); }\n\
         test('fifth', () => { expect(1).toBe(1); });\n\
         test('sixth', () => { expect(1).toBe(1); });\n",
    );
    let run = analyze(directory.path(), &[]);
    assert_eq!(run.json["testsAnalyzed"], 6, "{}", run.json_text);
    assert_eq!(run.json["unresolvedTests"], 0, "{}", run.json_text);
    assert_eq!(run.json["excludedFiles"], serde_json::json!([]));
    assert_eq!(
        run.json["findings"].as_array().unwrap().len(),
        3,
        "{}",
        run.json_text
    );
}

/// Benchmarks are counted and listed as not compared, never dropped.
#[test]
pub(super) fn the_analyzer_counts_benchmarks_as_not_compared() {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "work.bench.ts",
        "import { bench } from 'vitest';
bench('sqrt', () => { Math.sqrt(5); });
bench('cbrt', () => { Math.cbrt(5); });
",
    );
    write(directory.path(), "clean.test.ts", CLEAN);
    let run = analyze(directory.path(), &[]);
    assert_listed(
        &run,
        &[Expect {
            path: "work.bench.ts",
            reason: "unsupported-benchmark",
            others: &[],
            excluded: 2,
            total: 2,
        }],
    );
    assert_eq!(run.json["testsAnalyzed"], 3);
    assert_eq!(run.json["unresolvedTests"], 2);
}

/// Tests with nothing to compare leave the run complete by the analyzer.
#[test]
pub(super) fn the_analyzer_counts_tests_with_nothing_to_compare_without_listing_them() {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "trivial.test.ts",
        "import { test } from 'vitest';
test('empty', () => {});
test('no callback');
test('options only', { timeout: 1000 });
",
    );
    let run = analyze(directory.path(), &[]);
    assert_eq!(run.json["testsAnalyzed"], 3);
    assert_eq!(run.json["unresolvedTests"], 0);
    assert_eq!(run.json["incomplete"], false, "{:#}", run.json);
    assert_eq!(run.json["excludedFiles"], serde_json::json!([]));
    assert_eq!(run.json["blindFiles"], 0);
}

/// The config's severities rule the findings: a
/// rule turned off reports nothing and exits clean, an override reaches the findings that stay,
/// and an error-severity duplicate fails the quality gate.
#[test]
pub(super) fn the_analyzer_honors_the_configured_severities() {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "d.test.ts",
        "import { test, expect } from 'vitest';\ntest('one', () => { expect(1).toBe(1); });\ntest('two', () => { expect(1).toBe(1); });\n",
    );
    let run = |flags: &[&str]| {
        let output_dir = tempfile::tempdir().unwrap();
        let prefix = output_dir.path().join("report");
        let output = assert_cmd::Command::cargo_bin("vitest-dedup")
            .unwrap()
            .arg(directory.path())
            .args(["--reporters", "json", "--no-metrics", "--output"])
            .arg(&prefix)
            .args(flags)
            .output()
            .unwrap();
        let json = serde_json::from_str::<Value>(
            &std::fs::read_to_string(prefix.with_extension("json")).unwrap(),
        )
        .unwrap();
        (output.status.code(), json)
    };
    let (code, json) = run(&[]);
    assert_eq!(code, Some(1), "an error-severity duplicate fails the gate");
    assert_eq!(json["findings"][0]["rule"], "duplicate-test");
    assert_eq!(json["findings"][0]["severity"], "error");
    let (code, json) = run(&["--rule", "duplicate-test=off"]);
    assert_eq!(code, Some(0), "{json}");
    assert_eq!(json["findings"], serde_json::json!([]));
    let (code, json) = run(&["--rule", "duplicate-test=warning"]);
    assert_eq!(code, Some(0), "a warning stays under the default threshold");
    assert_eq!(json["findings"][0]["severity"], "warning");
}
