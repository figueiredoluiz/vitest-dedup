//! Owned exclusion scenarios.
use super::*;

/// Two runs over one project produce byte-identical reports and stderr.
#[test]
pub(super) fn two_runs_are_byte_identical() {
    let directory = tempfile::tempdir().unwrap();
    write(directory.path(), "clean.test.ts", CLEAN);
    for index in 0..8 {
        write(directory.path(), &format!("d{index}.test.ts"), DYNAMIC);
    }
    write(directory.path(), "with.test.ts", WITH);
    write(
        directory.path(),
        "binary.test.ts",
        b"\xff\xfe\x00bad".as_slice(),
    );
    let first = analyze(directory.path(), &[]);
    let second = analyze(directory.path(), &[]);
    assert_eq!(first.json_text, second.json_text);
    assert_eq!(first.jsonl_text, second.jsonl_text);
    assert_eq!(first.stderr, second.stderr);
}

/// A bidi character in a file name is stripped from every output.
#[test]
pub(super) fn a_hostile_file_name_is_sanitized_in_every_report() {
    let directory = tempfile::tempdir().unwrap();
    write(directory.path(), "clean.test.ts", CLEAN);
    write(
        directory.path(),
        "evil\u{202e}gnp.test.ts",
        b"\xff\xfe\x00bad".as_slice(),
    );
    let run = analyze(directory.path(), &[]);
    assert_eq!(run.json["excludedFiles"][0]["path"], "evilgnp.test.ts");
    assert!(!run.jsonl_text.contains('\u{202e}'));
    assert!(!run.stderr.contains('\u{202e}'));
}

/// The analyzer over the owned fixtures: floors on the work it did, and every file it excludes,
/// with its reasons and test count, pinned in `tests/fixtures/owned-exclusions.json`, so neither an
/// empty read nor an unexpected exclusion passes.
#[test]
pub(super) fn the_analyzer_reads_the_owned_fixtures() {
    // The corpus includes lone-surrogate titles. Deserialize only the population this check
    // verifies: serde_json::Value cannot represent every JavaScript string in the findings.
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let run: Population = serde_json::from_str(&json_report(&root.join("fixtures"), &[])).unwrap();
    assert!(run.files_analyzed >= 580, "{}", run.files_analyzed);
    assert!(run.tests_analyzed >= 1250, "{}", run.tests_analyzed);
    assert!(run.unresolved_tests > 0);
    let mut actual = std::collections::BTreeMap::new();
    for Excluded { path, mut pinned } in run.excluded_files {
        assert!(
            !["extraction-failed", "source-limit"].contains(&pinned.reason.as_str()),
            "{path}: {}",
            pinned.reason
        );
        pinned.other_reasons.sort();
        assert!(actual.insert(path.replace('\\', "/"), pinned).is_none());
    }
    // Every unresolved test belongs to an excluded file.
    let excluded: u64 = actual.values().map(|pinned| pinned.tests_excluded).sum();
    assert_eq!(excluded, run.unresolved_tests);
    let expected: Pins = serde_json::from_str(
        &std::fs::read_to_string(root.join("tests/fixtures/owned-exclusions.json")).unwrap(),
    )
    .unwrap();
    let entry = |pinned: &Pinned| serde_json::to_string(pinned).unwrap();
    let mut differences = Vec::new();
    let paths: std::collections::BTreeSet<_> = actual.keys().chain(expected.files.keys()).collect();
    for path in paths {
        match (actual.get(path), expected.files.get(path)) {
            (Some(now), None) => differences.push(format!("added {path:?}: {}", entry(now))),
            (None, Some(was)) => differences.push(format!("removed {path:?}: {}", entry(was))),
            (Some(now), Some(was)) if now != was => differences.push(format!(
                "changed {path:?}: {} (pinned {})",
                entry(now),
                entry(was)
            )),
            _ => {}
        }
    }
    assert!(
        differences.is_empty(),
        "owned-fixture exclusions differ from tests/fixtures/owned-exclusions.json:\n{}",
        differences.join("\n")
    );
}

/// A todo a name finding names is marked inert, and stays out of the quality gate's numerator as it
/// is out of its denominator; an empty test is counted in both. Over the owned recall source.
#[test]
pub(super) fn name_findings_on_todos_mark_them_inert_and_leave_the_gate_count() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures/recall/duplicate-test-name-empty-and-todo");
    let run = analyze(&fixture, &["--rule", "duplicate-test-name=error"]);
    assert_eq!(run.json["testsAnalyzed"], 10);
    let findings = run.json["findings"].as_array().unwrap();
    assert_eq!(findings.len(), 5, "{}", run.json_text);
    let inert = |title: &str| {
        findings
            .iter()
            .find(|finding| finding["titles"][0] == title)
            .unwrap_or_else(|| panic!("no finding {title}"))["inert"]
            .clone()
    };
    assert_eq!(inert("saves the cart"), serde_json::json!([true, true]));
    assert_eq!(inert("clears the cart"), serde_json::json!([true, true]));
    assert_eq!(
        inert("checkout > applies a coupon"),
        serde_json::json!([true, false])
    );
    assert_eq!(inert("loads the cart"), serde_json::json!([false, false]));
    // Five todos are not eligible; the two empty tests, the empty coupon and the totals pair are.
    let gate = &run.json["qualityGate"];
    assert_eq!(gate["eligibleCases"], 5);
    assert_eq!(gate["errorCases"], 5);
}

/// The name port reaches reporters, severity gates and line suppressions over the owned source.
#[test]
pub(super) fn name_findings_preserve_titles_severity_and_suppression() {
    let directory = tempfile::tempdir().unwrap();
    let source = include_str!("../../fixtures/oracle/name-collisions/cases.test.ts");
    write(directory.path(), "cases.test.ts", source);
    let result = analyze(
        directory.path(),
        &[
            "--rule",
            "duplicate-test=off",
            "--rule",
            "cross-file-duplicate=off",
            "--rule",
            "parameterization-candidate=off",
        ],
    );
    assert_eq!(result.json["testsAnalyzed"], 18);
    assert_name_stream_agrees(&result);
    assert_name_severity_exits(directory.path());
    let suppressed = source.replace(
        "test('collision'",
        "// vitest-dedup-disable-next-line the name is intentional\ntest('collision'",
    );
    write(directory.path(), "cases.test.ts", suppressed);
    let result = analyze(
        directory.path(),
        &[
            "--rule",
            "duplicate-test=off",
            "--rule",
            "cross-file-duplicate=off",
            "--rule",
            "parameterization-candidate=off",
        ],
    );
    assert_eq!(
        result.json["findings"].as_array().unwrap().len(),
        5,
        "{}",
        result.json_text
    );
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Excluded {
    path: String,
    #[serde(flatten)]
    pinned: Pinned,
}
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Population {
    files_analyzed: u64,
    tests_analyzed: u64,
    unresolved_tests: u64,
    excluded_files: Vec<Excluded>,
}
#[derive(serde::Deserialize)]
struct Pins {
    files: std::collections::BTreeMap<String, Pinned>,
}

/// Name-only severities preserve the exact operational/quality exit distinction.
fn assert_name_severity_exits(root: &Path) {
    for (severity, expected_exit) in [("off", 0), ("warning", 0), ("error", 1)] {
        let output = assert_cmd::Command::cargo_bin("vitest-dedup")
            .unwrap()
            .arg(root)
            .args([
                "--rule",
                "duplicate-test=off",
                "--rule",
                "cross-file-duplicate=off",
                "--rule",
                "parameterization-candidate=off",
                "--rule",
                &format!("duplicate-test-name={severity}"),
                "--reporters",
                "jsonl",
            ])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(expected_exit));
    }
}

/// Name findings retain all participant titles across both report surfaces.
fn assert_name_stream_agrees(result: &Run) {
    let findings = result.json["findings"].as_array().unwrap();
    // Four compared collisions, and the empty and todo pairs, which collide by name only.
    assert_eq!(findings.len(), 6, "{}", result.json_text);
    assert!(findings.iter().all(
        |finding| finding["rule"] == "duplicate-test-name" && finding["severity"] == "warning"
    ));
    let streamed: Vec<_> = result
        .jsonl
        .iter()
        .filter(|record| record["type"] == "finding")
        .collect();
    assert_eq!(streamed.len(), 6);
    assert_eq!(
        streamed
            .iter()
            .map(|finding| &finding["titles"])
            .collect::<Vec<_>>(),
        findings
            .iter()
            .map(|finding| &finding["titles"])
            .collect::<Vec<_>>()
    );
}
