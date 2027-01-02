//! Owned exclusion scenarios.
use super::*;

/// A refused manifest a shared helper needs reaches every file that imports the helper, and a file
/// with no test to leave out is still incomplete.
#[test]
pub(super) fn a_refused_manifest_behind_a_shared_helper_reaches_every_importer() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write(root, "clean.test.ts", CLEAN);
    write_refused_package(root);
    write(root, "helper.ts", "import { value } from 'owned';\nexport const read = () => value;\nexport const unused = 1;\n");
    let pair = "import { test, expect } from 'vitest';\nimport { read } from './helper';\ntest('first', () => expect(read()).toBe(1));\ntest('second', () => expect(read()).toBe(1));\n";
    write(root, "a.test.ts", pair);
    write(root, "b.test.ts", pair);
    let result = analyze(root, &[]);
    assert_eq!(result.json["testsAnalyzed"], 5);
    assert_eq!(
        result.json["unresolvedTests"], 4,
        "{:#}",
        result.json["excludedFiles"]
    );
    assert!(result.json["findings"].as_array().unwrap().is_empty());
    let listed: Vec<_> = result.json["excludedFiles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            (
                entry["path"].as_str().unwrap().to_owned(),
                entry["reason"].clone(),
            )
        })
        .collect();
    assert_eq!(
        listed,
        [
            (
                "a.test.ts".to_owned(),
                serde_json::json!("package-manifest-unreadable")
            ),
            (
                "b.test.ts".to_owned(),
                serde_json::json!("package-manifest-unreadable")
            ),
        ]
    );
}

/// A side-effect import needs the manifest even in a file with no tests.
#[test]
fn a_refused_manifest_behind_an_erased_binding_does_not_hide_a_side_effect_import() {
    // An unused TypeScript binding to the same helper is erased.
    let lone = tempfile::tempdir().unwrap();
    write(lone.path(), "clean.test.ts", CLEAN);
    write_refused_package(lone.path());
    write(
        lone.path(),
        "helper.ts",
        "import { value } from 'owned';\nexport const unused = value;\n",
    );
    write(
        lone.path(),
        "erased.test.ts",
        "import { unused } from './helper';\n",
    );
    write(lone.path(), "only.test.ts", "import './helper';\n");
    let result = analyze(lone.path(), &[]);
    assert_eq!(result.json["testsAnalyzed"], 1);
    assert_listed(
        &result,
        &[Expect {
            path: "only.test.ts",
            reason: "package-manifest-unreadable",
            others: &[],
            excluded: 0,
            total: 0,
        }],
    );
}

/// The analyzer's reasons for a test it leaves unresolved, one file each, beside a clean file
/// and files whose tests have nothing to compare, which are counted but not listed.
#[test]
pub(super) fn the_analyzer_lists_why_each_test_is_not_compared() {
    let directory = tempfile::tempdir().unwrap();
    write_comparison_scenarios(directory.path());
    write_wrapper_scenario(directory.path());
    let run = analyze(directory.path(), &[]);
    let unresolved = |path, reason, others, excluded, total| Expect {
        path,
        reason,
        others,
        excluded,
        total,
    };
    assert_listed(
        &run,
        &[
            unresolved("inside.test.ts", "registered-inside-function", &[], 1, 2),
            unresolved("named.test.ts", "named-callback", &[], 1, 1),
            unresolved("order.test.ts", "order-dependent-state", &[], 1, 2),
            unresolved("spread.test.ts", "unreadable-callback", &[], 1, 2),
            unresolved("unprovable.test.ts", "incomplete-trace", &[], 0, 1),
            unresolved(
                "wrapped.test.ts",
                "registered-elsewhere",
                &["helper-effects-unproved"],
                3,
                3,
            ),
        ],
    );
    assert_eq!(run.json["testsAnalyzed"], 15);
    assert_eq!(run.json["unresolvedTests"], 7);
    assert_eq!(run.json["incompleteCauses"]["unresolvedContexts"], 7);
    // `named.test.ts` and `wrapped.test.ts` have every test unresolved; `assert_listed` ties each
    // count to its entry. `unprovable.test.ts` holds a class the trace cannot read: reported, and
    // it excludes nothing.
    assert_eq!(run.json["blindFiles"], 2);
    assert_kept_duplicate_pairs(&run);
}

/// Ordinary source fixtures each isolate a different refusal reason.
fn write_comparison_scenarios(root: &Path) {
    write(root, "clean.test.ts", CLEAN);
    write(
        root,
        "empty.test.ts",
        "import { test, expect } from 'vitest';
test('empty', () => {});
test('kept', () => { expect(1).toBe(1); });
",
    );
    write(
        root,
        "missing.test.ts",
        "import { test } from 'vitest';
test('no callback');
",
    );
    write(
        root,
        "inside.test.ts",
        "import { test, expect } from 'vitest';
export function later() { test('inside', () => { expect(1).toBe(1); }); }
test('kept', () => { expect(1).toBe(1); });
",
    );
    write(
        root,
        "named.test.ts",
        "import { test, expect } from 'vitest';
function check() { expect(1).toBe(1); }
test('named', check);
",
    );
    write_stateful_scenarios(root);
}

/// The wrapper fixture retains its registration uncertainty and ordinary companion.
fn write_wrapper_scenario(root: &Path) {
    // A `let` helper may be reassigned before the call, so its effects stay unproved; a
    // `function` or `const` helper called here would be expanded instead.
    write(
        root,
        "wrapped.test.ts",
        "import { test, expect } from 'vitest';
let suite = () => { test('inner', () => { expect(1).toBe(1); }); };
suite();
test('kept', () => { expect(1).toBe(1); });
",
    );
}

/// The oversized owned package manifest is refused independently of each importing route.
fn write_refused_package(root: &Path) {
    write(
        root,
        "node_modules/owned/index.js",
        "export const value = 1;",
    );
    write(
        root,
        "node_modules/owned/package.json",
        format!("{{\"name\":\"owned\"}}{}", " ".repeat(1024 * 1024)),
    );
}

/// State writes, incomplete traces and spread callbacks retain independent fixture bodies.
fn write_stateful_scenarios(root: &Path) {
    write(
        root,
        "order.test.ts",
        "import { test, expect } from 'vitest';
let count = 0;
test('writes', () => { count = 1; expect(count).toBe(1); });
test('reads', () => { expect(count).toBe(0); });
",
    );
    write(
        root,
        "unprovable.test.ts",
        "import { test } from 'vitest';
test('unprovable', () => {
  class C { [key]() {} }
  new C();
});
",
    );
    write(
        root,
        "spread.test.ts",
        "import { test, expect } from 'vitest';
test('spread', ...[() => { expect(1).toBe(1); }]);
test('kept', () => { expect(1).toBe(1); });
",
    );
}

/// Refused cases stay outside the exact spanning pair of ordinary tests.
fn assert_kept_duplicate_pairs(run: &Run) {
    // The one relationship the ported rules claim: three files spell the identical `kept` test,
    // reported as the spanning set of pairs. Every excluded test above stays out of every group;
    // `wrapped.test.ts` is excluded whole, its unproved runner invocation withholding the scope,
    // so no finding reaches it.
    let findings = run.json["findings"].as_array().unwrap();
    assert_eq!(findings.len(), 2, "{}", run.jsonl_text);
    let spelling: Vec<(String, Vec<String>)> = findings
        .iter()
        .map(|finding| {
            assert_eq!(finding["rule"], "cross-file-duplicate");
            assert_eq!(finding["severity"], "warning");
            (
                finding["message"].as_str().unwrap().to_owned(),
                finding["locations"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|location| location["path"].as_str().unwrap().to_owned())
                    .collect(),
            )
        })
        .collect();
    assert_eq!(
        spelling,
        vec![
            (
                "2 tests across 2 files have identical bodies under an equivalent context"
                    .to_owned(),
                vec!["empty.test.ts".to_owned(), "inside.test.ts".to_owned()]
            ),
            (
                "2 tests across 2 files have identical bodies under an equivalent context"
                    .to_owned(),
                vec!["inside.test.ts".to_owned(), "spread.test.ts".to_owned()]
            ),
        ]
    );
}
