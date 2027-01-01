//! shell modes preserve full analysis while narrowing only final findings.
#[path = "support/git.rs"]
mod fixture_git;
#[path = "next_modes/revision.rs"]
mod revision;
use serde_json::Value;
use std::path::Path;
use std::process::Command;

/// Invoke the freshly built standalone binary and parse its complete JSONL stream.
fn run(root: &Path, flags: &[&str]) -> (i32, Vec<Value>, String) {
    let output = assert_cmd::Command::cargo_bin("vitest-dedup")
        .unwrap()
        .arg(root)
        .args(["--reporters", "jsonl", "--no-metrics", "--no-memory-cap"])
        .args(flags)
        .output()
        .unwrap();
    let records = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    (
        output.status.code().unwrap(),
        records,
        String::from_utf8(output.stderr).unwrap(),
    )
}

/// Run a fixture operation independently of inherited Git repository/configuration overrides.
fn git_command(root: &Path) -> Command {
    fixture_git::command(root)
}

/// Execute a fixture command through the same isolated repository environment.
fn git(root: &Path, args: &[&str]) -> std::process::Output {
    let output = git_command(root).args(args).output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

#[path = "next_modes/fixture_git.rs"]
mod fixture_git_contracts;

/// The summary exists exactly once and counts every analyzed test before findings are inspected.
fn summary(records: &[Value], tests: u64) -> &Value {
    let summaries: Vec<_> = records.iter().filter(|r| r["type"] == "summary").collect();
    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries[0]["testsAnalyzed"], tests);
    summaries[0]
}

/// Retained suppression storage belongs to the run independently of the engine populations.
#[test]
fn debug_memory_reports_the_suppression_index() {
    let dir = tempfile::tempdir().unwrap();
    for (comment, has_directive) in [
        ("// ordinary comment", false),
        ("// vitest-dedup-disable-next-line example", true),
    ] {
        let source = format!("import {{test,expect}} from 'vitest';\n{comment}\ntest('example',()=>expect(1).toBe(1));");
        std::fs::write(dir.path().join("a.test.ts"), source).unwrap();
        let (code, records, stderr) = run(dir.path(), &["--debug-memory"]);
        assert_eq!(code, 0, "{stderr}");
        summary(&records, 1);
        let snapshots: Vec<_> = records
            .iter()
            .filter(|row| row["type"] == "memory")
            .collect();
        assert_eq!(snapshots.len(), 1);
        let snapshot = snapshots[0];
        let fields = &snapshot["fields"];
        let bytes = fields["inlineSuppressions"].as_u64().unwrap_or_default();
        assert_eq!(bytes > 0, has_directive);
        let total = fields["engine"].as_u64().unwrap() + bytes;
        assert_eq!(snapshot["retainedBytes"], total);
        assert_eq!(snapshot["bytesPerTest"], total);
    }
}

/// The memory record's engine fields are exhaustive.
#[test]
fn debug_memory_accounts_for_engine_populations() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.test.ts"),"import {test,expect} from 'vitest';test('a',()=>expect(1).toBe(1));test('b',()=>expect(1).toBe(1));").unwrap();
    let (code, records, stderr) = run(dir.path(), &["--debug-memory"]);
    assert_eq!(code, 1, "{stderr}");
    summary(&records, 2);
    let memory: Vec<_> = records.iter().filter(|r| r["type"] == "memory").collect();
    assert_eq!(memory.len(), 1);
    let memory = memory[0];
    let total = memory["retainedBytes"].as_u64().unwrap();
    assert!(total > 0);
    assert_eq!(memory["fields"]["engine"], total);
    assert_eq!(
        memory["engineFields"]
            .as_object()
            .unwrap()
            .values()
            .map(|n| n.as_u64().unwrap())
            .sum::<u64>(),
        total
    );
    assert_eq!(memory["bytesPerTest"], total / 2);
    assert!(memory["engineMemoryNotice"]
        .as_str()
        .unwrap()
        .contains("private hash-table"));
    assert_eq!(
        records
            .iter()
            .filter(|r| r["rule"] == "duplicate-test")
            .count(),
        1
    );
}

/// An unchanged twin remains analyzed when the other participant changes; wholly unchanged
/// findings are withheld visibly rather than presented as a complete clean result.
#[test]
fn changed_files_filter_findings_after_full_analysis() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["a.test.ts", "b.test.ts"] {
        std::fs::write(
            dir.path().join(name),
            "import {test,expect} from 'vitest';test('same',()=>expect(1).toBe(1));",
        )
        .unwrap();
    }
    git(dir.path(), &["init", "-q"]);
    git(dir.path(), &["config", "user.name", "Fixture"]);
    git(
        dir.path(),
        &["config", "user.email", "fixture@example.invalid"],
    );
    git(dir.path(), &["add", "."]);
    git(
        dir.path(),
        &["commit", "-q", "-m", "test(fixture): establish base"],
    );
    let (code, records, stderr) = run(
        dir.path(),
        &["--changed-since", "HEAD", "--fail-on-incomplete"],
    );
    assert_eq!(code, 2, "{stderr}");
    let sum = summary(&records, 2);
    assert_eq!(sum["incomplete"], true);
    assert_eq!(sum["modes"]["withheldUnchanged"], 1);
    assert_eq!(records.iter().filter(|r| r["type"] == "finding").count(), 0);
    let path = dir.path().join("b.test.ts");
    let mut source = std::fs::read_to_string(&path).unwrap();
    source.push_str("\n// changed\n");
    std::fs::write(path, source).unwrap();
    let (code, records, stderr) = run(dir.path(), &["--changed-since", "HEAD"]);
    assert_eq!(code, 0, "{stderr}");
    let sum = summary(&records, 2);
    assert_eq!(sum["modes"]["withheldUnchanged"], 0);
    assert_eq!(sum["incomplete"], false);
    assert_eq!(
        records
            .iter()
            .filter(|r| r["rule"] == "cross-file-duplicate")
            .count(),
        1
    );
    let (code, _, stderr) = run(dir.path(), &["--changed-since", "not-a-revision"]);
    assert_eq!(code, 2);
    assert!(stderr.contains("not-a-revision"));
}

/// Build the two-file Git fixture before testing baseline, changed scope and suppression.
fn baseline_fixture() -> (tempfile::TempDir, &'static str) {
    let dir = tempfile::tempdir().unwrap();
    let source = "import {test,expect} from 'vitest';\ntest('same',()=>expect(1).toBe(1));\n";
    for name in ["a.test.ts", "b.test.ts"] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    git(dir.path(), &["init", "-q"]);
    git(dir.path(), &["config", "user.name", "Fixture"]);
    git(
        dir.path(),
        &["config", "user.email", "fixture@example.invalid"],
    );
    git(dir.path(), &["add", "."]);
    git(
        dir.path(),
        &[
            "commit",
            "-q",
            "-m",
            "test(fixture): establish baseline source",
        ],
    );
    (dir, source)
}

/// Versioned file baselines compose with changed-file filtering and inline suppression in order.
#[test]
fn file_baselines_compose_with_changed_scope_and_suppression() {
    let (dir, source) = baseline_fixture();
    let baseline = dir.path().join("baseline.json");
    let path = baseline.to_str().unwrap();
    let (code, records, stderr) = run(dir.path(), &["--baseline", path, "--update-baseline"]);
    assert_eq!(code, 0, "{stderr}");
    summary(&records, 2);
    let stored: Value = serde_json::from_str(&std::fs::read_to_string(&baseline).unwrap()).unwrap();
    assert_eq!(stored["fingerprintVersion"], "vitestDedupFingerprint/v3");
    let (code, records, stderr) = run(dir.path(), &["--baseline", path, "--changed-since", "HEAD"]);
    assert_eq!(code, 0, "{stderr}");
    let sum = summary(&records, 2);
    assert_eq!(sum["modes"]["withheldUnchanged"], 1);
    assert_eq!(sum["modes"]["baselined"], 0);
    assert_eq!(sum["incomplete"], true);
    let changed = dir.path().join("b.test.ts");
    std::fs::write(&changed, format!("{source}// changed\n")).unwrap();
    let (code, records, stderr) = run(
        dir.path(),
        &[
            "--baseline",
            path,
            "--changed-since",
            "HEAD",
            "--fail-on-new",
            "0",
        ],
    );
    assert_eq!(code, 0, "{stderr}");
    let sum = summary(&records, 2);
    assert_eq!(sum["modes"]["withheldUnchanged"], 0);
    assert_eq!(sum["modes"]["baselined"], 1);
    assert_eq!(sum["modes"]["newFindings"], 0);
    assert_eq!(sum["incomplete"], false);
    std::fs::write(
        &changed,
        source.replace(
            "test('same'",
            "// vitest-dedup-disable-next-line intentional duplicate\ntest('same'",
        ),
    )
    .unwrap();
    let (code, records, stderr) = run(dir.path(), &["--baseline", path, "--changed-since", "HEAD"]);
    assert_eq!(code, 0, "{stderr}");
    let sum = summary(&records, 2);
    assert_eq!(sum["modes"]["suppressionsApplied"], 1);
    assert_eq!(sum["modes"]["baselined"], 0);
    assert_eq!(records.iter().filter(|r| r["type"] == "finding").count(), 0);
}
