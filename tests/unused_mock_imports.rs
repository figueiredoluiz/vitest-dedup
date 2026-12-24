//! Proved mocking imports preserve closed helper expansion and its finding controls.

use serde_json::Value;
use std::fs;

const SOURCES: &[(&str, &str)] = &[
    (
        "escaped-mock-runner.ts",
        include_str!("../fixtures/oracle/unused-mock-imports/escaped-mock-runner.ts"),
    ),
    (
        "helper-alias.test.ts",
        include_str!("../fixtures/oracle/unused-mock-imports/helper-alias.test.ts"),
    ),
    (
        "helper-different.test.ts",
        include_str!("../fixtures/oracle/unused-mock-imports/helper-different.test.ts"),
    ),
    (
        "helper-escape.test.ts",
        include_str!("../fixtures/oracle/unused-mock-imports/helper-escape.test.ts"),
    ),
    (
        "subject.ts",
        include_str!("../fixtures/oracle/unused-mock-imports/subject.ts"),
    ),
    (
        "mock-runner.ts",
        include_str!("../fixtures/oracle/unused-mock-imports/mock-runner.ts"),
    ),
    (
        "alias.test.ts",
        include_str!("../fixtures/oracle/unused-mock-imports/alias.test.ts"),
    ),
    (
        "different.test.ts",
        include_str!("../fixtures/oracle/unused-mock-imports/different.test.ts"),
    ),
    (
        "escape.test.ts",
        include_str!("../fixtures/oracle/unused-mock-imports/escape.test.ts"),
    ),
    (
        "module.test.ts",
        include_str!("../fixtures/oracle/unused-mock-imports/module.test.ts"),
    ),
    (
        "setup.test.ts",
        include_str!("../fixtures/oracle/unused-mock-imports/setup.test.ts"),
    ),
    (
        "helper-use.test.ts",
        include_str!("../fixtures/oracle/unused-mock-imports/helper-use.test.ts"),
    ),
    (
        "hook.test.ts",
        include_str!("../fixtures/oracle/unused-mock-imports/hook.test.ts"),
    ),
    (
        "implicit.test.tsx",
        include_str!("../fixtures/oracle/unused-mock-imports/implicit.test.tsx"),
    ),
    (
        "runner.ts",
        include_str!("../fixtures/oracle/unused-mock-imports/runner.ts"),
    ),
    (
        "unused-runner.ts",
        include_str!("../fixtures/oracle/unused-mock-imports/unused-runner.ts"),
    ),
    (
        "exported-runner.ts",
        include_str!("../fixtures/oracle/unused-mock-imports/exported-runner.ts"),
    ),
    (
        "control.test.ts",
        include_str!("../fixtures/oracle/unused-mock-imports/control.test.ts"),
    ),
    (
        "unused.test.ts",
        include_str!("../fixtures/oracle/unused-mock-imports/unused.test.ts"),
    ),
    (
        "types.test.ts",
        include_str!("../fixtures/oracle/unused-mock-imports/types.test.ts"),
    ),
    (
        "helper.test.ts",
        include_str!("../fixtures/oracle/unused-mock-imports/helper.test.ts"),
    ),
    (
        "used.test.ts",
        include_str!("../fixtures/oracle/unused-mock-imports/used.test.ts"),
    ),
    (
        "exported.test.ts",
        include_str!("../fixtures/oracle/unused-mock-imports/exported.test.ts"),
    ),
];

const CASES: &[(&str, u64, usize)] = &[
    ("implicit.test.tsx", 4, 0),
    ("control.test.ts", 0, 2),
    ("unused.test.ts", 0, 2),
    ("types.test.ts", 0, 2),
    ("helper.test.ts", 0, 2),
    ("used.test.ts", 0, 2),
    ("alias.test.ts", 0, 2),
    ("different.test.ts", 0, 1),
    ("escape.test.ts", 4, 0),
    ("module.test.ts", 4, 0),
    ("setup.test.ts", 4, 0),
    ("helper-use.test.ts", 0, 2),
    ("helper-alias.test.ts", 0, 2),
    ("helper-different.test.ts", 0, 1),
    ("helper-escape.test.ts", 4, 0),
    ("hook.test.ts", 4, 0),
    ("exported.test.ts", 4, 0),
];

/// Each scope is measured separately so cross-file matches cannot hide missing expansions.
#[test]
fn unused_mock_imports_preserve_expansion_and_findings() {
    for &(file, excluded, groups) in CASES {
        let root = tempfile::tempdir().unwrap();
        for &(name, source) in SOURCES {
            if !name.contains(".test.") || name == file {
                fs::write(root.path().join(name), source).unwrap();
            }
        }
        let output = assert_cmd::Command::cargo_bin("vitest-dedup")
            .unwrap()
            .arg(root.path())
            .args([
                "--vitest-major",
                "5",
                "--reporters",
                "jsonl",
                "--emit-test-fingerprints",
            ])
            .output()
            .unwrap();
        assert!(matches!(output.status.code(), Some(0..=2)));
        let records: Vec<Value> = String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let summary = records
            .iter()
            .find(|record| record["type"] == "summary")
            .unwrap();
        assert_eq!(summary["testsAnalyzed"], 4, "{file}: {summary}");
        assert_eq!(
            summary["exclusions"]["tests"], excluded,
            "{file}: {summary}"
        );
        let duplicates = records
            .iter()
            .filter(|record| record["type"] == "finding" && record["rule"] == "duplicate-test")
            .count();
        assert_eq!(duplicates, groups, "{file}");
    }
}
