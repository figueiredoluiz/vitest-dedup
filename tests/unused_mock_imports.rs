//! Unused mocking imports preserve closed helper expansion and its finding controls.

use serde_json::Value;
use std::fs;

const SOURCES: &[(&str, &str)] = &[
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

/// Each scope is measured separately so cross-file matches cannot hide missing expansions.
#[test]
fn unused_mock_imports_preserve_expansion_and_findings() {
    for (file, excluded) in [
        ("implicit.test.tsx", 4),
        ("control.test.ts", 0),
        ("unused.test.ts", 0),
        ("types.test.ts", 0),
        ("helper.test.ts", 0),
        ("used.test.ts", 4),
        ("exported.test.ts", 4),
    ] {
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
        assert_eq!(duplicates, if excluded == 0 { 2 } else { 0 }, "{file}");
    }
}
