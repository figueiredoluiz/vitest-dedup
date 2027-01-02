//! Owned exclusion scenarios.
use super::*;

/// An import that left the root is the primary reason, ahead of the helper refusal it causes.
#[test]
pub(super) fn an_import_leaving_the_root_leads_the_helper_refusal_it_causes() {
    let guard = tempfile::tempdir().unwrap();
    let root = guard.path().join("root");
    write(&root, "clean.test.ts", CLEAN);
    write(
        &root,
        "tsconfig.json",
        r#"{"compilerOptions":{"baseUrl":".","paths":{"@out/*":["../outside/*"]}}}"#,
    );
    write(
        guard.path(),
        "outside/target.ts",
        "import { test, expect } from 'vitest';\nexport function run() { test('a', () => { expect(1).toBe(1); }); }\n",
    );
    write(
        &root,
        "outside.test.ts",
        "import { run } from '@out/target';\nrun();\n",
    );
    let run = analyze(&root, &[]);
    let (reason, others): (&str, &[&str]) = ("import-outside-root", &[]);
    assert_listed(
        &run,
        &[Expect {
            path: "outside.test.ts",
            reason,
            others,
            excluded: 0,
            total: 0,
        }],
    );
}

/// A project whose `globals` cannot be read lists its files as globals-undetermined.
#[test]
pub(super) fn an_undetermined_globals_setting_is_globals_undetermined() {
    scenario(
        &[
            (
                "vitest.config.ts",
                "export default { test: { projects: [ { test: { name: 'a', include: ['a/**/*.test.ts'], globals: true } }, { test: { name: 'b', include: ['b/**/*.test.ts'], globals: computeIt() } } ] } };\n",
            ),
            ("b/g.test.ts", CLEAN),
        ],
        &[],
        &[
            // The clean control at the root is governed by no project here, so it is skipped by
            // classification, not excluded; only the file in the undetermined project is listed.
            Expect { path: "b/g.test.ts", reason: "globals-undetermined", others: &[], excluded: 0, total: 1 },
        ],
    );
}

/// The analyzer lists an undetermined `globals` too, after its own reasons for the file.
#[test]
pub(super) fn the_analyzer_keeps_an_undetermined_globals_setting() {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        "export default { test: { globals: computeIt() } };\n",
    );
    write(directory.path(), "g.test.ts", CLEAN);
    write(
        directory.path(),
        "o.test.ts",
        "import { test, expect } from 'vitest';
let count = 0;
test('writes', () => { count = 1; expect(count).toBe(1); });
test('reads', () => { expect(count).toBe(0); });
",
    );
    let run = analyze(directory.path(), &[]);
    assert_listed(
        &run,
        &[
            Expect {
                path: "g.test.ts",
                reason: "globals-undetermined",
                others: &[],
                excluded: 0,
                total: 1,
            },
            Expect {
                path: "o.test.ts",
                reason: "order-dependent-state",
                others: &["globals-undetermined"],
                excluded: 1,
                total: 2,
            },
        ],
    );
}

/// A file that is not UTF-8 is listed as unreadable.
#[test]
pub(super) fn a_file_that_is_not_utf8_is_unreadable() {
    let directory = tempfile::tempdir().unwrap();
    write(directory.path(), "clean.test.ts", CLEAN);
    write(
        directory.path(),
        "binary.test.ts",
        b"\xff\xfe\x00bad".as_slice(),
    );
    let run = analyze(directory.path(), &[]);
    assert_listed(
        &run,
        &[Expect {
            path: "binary.test.ts",
            reason: "unreadable",
            others: &[],
            excluded: 0,
            total: 0,
        }],
    );
}

/// Files left unread by the memory budget are listed in discovery order.
#[test]
pub(super) fn files_left_unanalyzed_by_the_memory_budget_are_memory_budget() {
    let directory = tempfile::tempdir().unwrap();
    for file in 0..10 {
        let tests: String = (0..400)
            .map(|test| {
                format!(
                    "test('case {file} {test}', () => {{ expect(add({}, 1)).toBe({}); }});\n",
                    test % 10,
                    test % 10 + 1
                )
            })
            .collect();
        write(
            directory.path(),
            &format!("f{file}.test.ts"),
            format!(
                "import {{ test, expect }} from 'vitest';\nimport {{ add }} from './add';\n{tests}"
            ),
        );
    }
    let run = analyze(directory.path(), &["--max-memory", "1"]);
    let skipped = run.json["incompleteCauses"]["filesOverMemoryBudget"]
        .as_u64()
        .unwrap();
    assert_eq!(run.json["filesAnalyzed"], 1);
    assert_eq!(run.json["testsAnalyzed"], 400);
    assert_eq!(skipped, 9);
    let listed = run.json["excludedFiles"].as_array().unwrap();
    assert_eq!(listed.len() as u64, skipped);
    for (offset, entry) in listed.iter().enumerate() {
        // The unread tail, in the order discovery read the files.
        assert_eq!(entry["path"], format!("f{}.test.ts", offset + 1));
        assert_eq!(entry["reason"], "memory-budget");
        assert_eq!(entry["testsTotal"], 0);
    }
    assert_eq!(run.json["exclusions"]["reasons"][0]["files"], skipped);
}

/// The analyzer stops at the memory budget. Without HTML output it charges no retained bytes,
/// so the RSS backstop, below the process's startup footprint at one megabyte, stops the run.
#[test]
pub(super) fn the_analyzer_stops_at_the_memory_budget() {
    let directory = tempfile::tempdir().unwrap();
    for file in 0..3 {
        write(
            directory.path(),
            &format!("f{file}.test.ts"),
            format!("import {{ test, expect }} from 'vitest';\ntest('t{file}', () => {{ expect({file}).toBe({file}); }});\n"),
        );
    }
    let run = analyze(directory.path(), &["--max-memory", "1"]);
    assert_eq!(run.json["incompleteCauses"]["filesOverMemoryBudget"], 2);
    let reasons: Vec<_> = run.json["excludedFiles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["reason"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(reasons, ["memory-budget", "memory-budget"]);
}

/// A required manifest refusal has one stable code across JSON, JSONL and the terminal histogram.
#[test]
pub(super) fn refused_package_metadata_is_reported_without_tainting_independent_files() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write(root, "clean.test.ts", CLEAN);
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
    write(root, "dependent.test.ts", "import { test, expect } from 'vitest';\nimport { value } from 'owned';\ntest('first', () => expect(value).toBe(1));\ntest('second', () => expect(value).toBe(1));\n");
    // The oversized manifest is refused and only the dependent file's tests are left out.
    {
        let result = analyze(root, &[]);
        assert_eq!(result.json["testsAnalyzed"], 3);
        assert_eq!(result.json["unresolvedTests"], 2);
        assert!(result.json["findings"].as_array().unwrap().is_empty());
        assert_listed(
            &result,
            &[Expect {
                path: "dependent.test.ts",
                reason: "package-manifest-unreadable",
                others: &[],
                excluded: 2,
                total: 2,
            }],
        );
    }
}
