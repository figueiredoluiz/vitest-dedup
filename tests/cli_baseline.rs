//! CLI baseline output-path and positional-path contracts.

use vitest_dedup::modes::load_baseline;

/// A bare baseline filename uses the caller's working directory without changing global cwd.
#[test]
fn a_bare_baseline_filename_is_written_in_the_cli_working_directory() {
    let directory = tempfile::tempdir().unwrap();
    let analysis = directory.path().join("analysis");
    std::fs::create_dir(&analysis).unwrap();
    std::fs::write(
        analysis.join("a.test.ts"),
        "import {test, expect} from 'vitest'; test('a', () => expect(1).toBe(1));\n",
    )
    .unwrap();
    let output = assert_cmd::Command::cargo_bin("vitest-dedup")
        .unwrap()
        .current_dir(directory.path())
        .arg(&analysis)
        .args(["--baseline", "baseline.json", "--update-baseline"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        load_baseline(&directory.path().join("baseline.json"))
            .unwrap()
            .total(),
        0
    );
    assert!(!analysis.join("baseline.json").exists());
}

const DUPLICATES: &str = "import {test, expect} from 'vitest';\n\
    test('a', () => { expect(1).toBe(1); });\n\
    test('b', () => { expect(1).toBe(1); });\n";

/// The CLI applies suppression before recording debt, retaining the unsuppressed pair.
#[test]
fn suppressed_pairs_never_enter_the_updated_baseline() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let source = "import {test, expect} from 'vitest';\n\
        test('a', () => { expect(1).toBe(1); });\n\
        test('b', () => { expect(1).toBe(1); });\n\
        test('c', () => { expect(1).toBe(1); });\n";
    let path = root.join("a.test.ts");
    std::fs::write(&path, source).unwrap();
    let plain = run_with_report(root, &["--rule", "duplicate-test=error"]).unwrap();
    assert_eq!(plain["testsAnalyzed"], 3);
    let original = plain["findings"].as_array().unwrap();
    assert_eq!(original.len(), 2, "{plain}");
    assert_eq!(original[0]["rule"], "duplicate-test");
    assert_eq!(original[0]["titles"], serde_json::json!(["a", "b"]));
    assert_eq!(original[1]["titles"], serde_json::json!(["b", "c"]));
    let needle = "test('a'";
    assert_eq!(source.matches(needle).count(), 1);
    std::fs::write(
        &path,
        source.replacen(
            needle,
            "// vitest-dedup-disable-next-line intentional pair\ntest('a'",
            1,
        ),
    )
    .unwrap();
    let report = run_with_report(
        root,
        &[
            "--rule",
            "duplicate-test=error",
            "--baseline",
            "base.json",
            "--update-baseline",
        ],
    )
    .unwrap();
    assert_eq!(report["testsAnalyzed"], 3);
    let findings = report["findings"].as_array().unwrap();
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0]["titles"], serde_json::json!(["b", "c"]));
    assert_eq!(load_baseline(&root.join("base.json")).unwrap().total(), 1);
}

/// Runs the binary in `cwd` with `args` and returns the JSON report it wrote to `out.json`.
fn run_with_report(cwd: &std::path::Path, args: &[&str]) -> Option<serde_json::Value> {
    let report = cwd.join("out.json");
    let _ = std::fs::remove_file(&report);
    assert_cmd::Command::cargo_bin("vitest-dedup")
        .unwrap()
        .current_dir(cwd)
        .args(["--reporters", "json", "--output", "out"])
        .args(args)
        .output()
        .unwrap();
    let text = std::fs::read_to_string(report).ok()?;
    Some(serde_json::from_str(&text).unwrap())
}

/// The GitHub Action passes its `path` input after `--`, so a flag-shaped path names a directory
/// and cannot rewrite the baseline.
#[test]
fn a_flag_shaped_path_after_the_delimiter_cannot_update_the_baseline() {
    let directory = tempfile::tempdir().unwrap();
    let cwd = directory.path();
    let target = cwd.join("--update-baseline");
    std::fs::create_dir(&target).unwrap();
    std::fs::write(target.join("a.test.ts"), DUPLICATES).unwrap();
    let seed = cwd.join("seed");
    std::fs::create_dir(&seed).unwrap();
    std::fs::write(
        seed.join("a.test.ts"),
        "import {test, expect} from 'vitest'; test('a', () => expect(1).toBe(1));\n",
    )
    .unwrap();
    run_with_report(
        cwd,
        &["--baseline", "base.json", "--update-baseline", "seed"],
    )
    .unwrap();
    let seeded = std::fs::read(cwd.join("base.json")).unwrap();

    let report = run_with_report(cwd, &["--baseline", "base.json", "--", "--update-baseline"])
        .expect("the named directory is analyzed");
    assert_eq!(report["filesAnalyzed"], 1);
    assert!(!report["findings"].as_array().unwrap().is_empty());
    assert_eq!(std::fs::read(cwd.join("base.json")).unwrap(), seeded);

    // Without the delimiter the same word is the flag and rewrites the baseline.
    run_with_report(cwd, &["--baseline", "base.json", "--update-baseline"]);
    assert_ne!(std::fs::read(cwd.join("base.json")).unwrap(), seeded);
}

/// After `--`, `check` is a directory, not the subcommand.
#[test]
fn check_after_the_delimiter_is_a_directory() {
    let directory = tempfile::tempdir().unwrap();
    let cwd = directory.path();
    for name in ["check", "other"] {
        std::fs::create_dir(cwd.join(name)).unwrap();
        std::fs::write(cwd.join(name).join("a.test.ts"), DUPLICATES).unwrap();
    }
    let report = run_with_report(cwd, &["--", "check"]).expect("the named directory is analyzed");
    assert_eq!(report["filesAnalyzed"], 1);
}

/// A run of the analyzer over `directory` with `args`, as `(exit, stdout, stderr)`.
fn analyze(directory: &std::path::Path, args: &[&str]) -> (i32, String, String) {
    let output = assert_cmd::Command::cargo_bin("vitest-dedup")
        .unwrap()
        .arg(directory)
        .args(args)
        .output()
        .unwrap();
    (
        output.status.code().unwrap(),
        String::from_utf8(output.stdout).unwrap(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

/// A test titled `title`, whose body all of a file's copies share.
fn copy(title: &str) -> String {
    format!("test('{title}', () => {{ expect(1).toBe(1); expect(2).toBe(2); }});\n")
}

/// The source of a test file holding `tests`.
fn source(tests: &[&str]) -> String {
    let body: String = tests.iter().map(|title| copy(title)).collect();
    format!("import {{ test, expect }} from 'vitest';\n{body}")
}

/// The duplicate-test records of a JSONL report, and how many of them are baselined.
fn duplicates(stdout: &str) -> (usize, usize) {
    let records: Vec<serde_json::Value> = stdout
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .filter(|record: &serde_json::Value| record["rule"] == "duplicate-test")
        .collect();
    let baselined = records.iter().filter(|record| record["baselined"] == true);
    (records.len(), baselined.count())
}

/// Recorded findings stop counting, a new one still does, and each carries the `v3` identity.
#[test]
fn a_baseline_is_recorded_and_applied() {
    let directory = tempfile::tempdir().unwrap();
    let test_file = directory.path().join("a.test.ts");
    std::fs::write(&test_file, source(&["one", "two"])).unwrap();
    let path = directory.path().join("baseline.json");
    let path = path.to_str().unwrap();
    let args = ["--reporters", "jsonl", "--baseline", path];
    let (exit, _, stderr) = analyze(
        directory.path(),
        &[&args[..], &["--update-baseline"]].concat(),
    );
    assert_eq!(exit, 0, "{stderr}");
    let written: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(written["fingerprintVersion"], "vitestDedupFingerprint/v3");
    let (exit, stdout, stderr) = analyze(directory.path(), &args);
    assert_eq!(exit, 0, "{stderr}");
    assert_eq!(duplicates(&stdout), (1, 1));
    assert!(stdout.contains("vitestDedupFingerprint/v3:"), "{stdout}");
    std::fs::write(&test_file, source(&["one", "two", "three"])).unwrap();
    let (exit, stdout, _) = analyze(directory.path(), &args);
    assert_eq!(exit, 1);
    assert_eq!(duplicates(&stdout), (2, 1));
}

/// Equal fingerprints are counted: accepting one of two copies still reports the other.
#[test]
fn a_baseline_collision_is_counted() {
    let directory = tempfile::tempdir().unwrap();
    let test_file = directory.path().join("a.test.ts");
    std::fs::write(&test_file, source(&["same", "same"])).unwrap();
    let path = directory.path().join("baseline.json");
    let path = path.to_str().unwrap();
    let args = ["--reporters", "jsonl", "--baseline", path];
    analyze(
        directory.path(),
        &[&args[..], &["--update-baseline"]].concat(),
    );
    std::fs::write(&test_file, source(&["same", "same", "same"])).unwrap();
    let (exit, stdout, _) = analyze(directory.path(), &args);
    assert_eq!(exit, 1);
    assert_eq!(duplicates(&stdout), (2, 1));
}

/// A baseline an earlier release wrote (`vitestDedupFingerprint/v1`) is refused, naming both
/// versions and the way out, which also works: a half-matching baseline would read as unexplained
/// new findings.
#[test]
fn an_earlier_release_baseline_is_refused_with_the_way_out() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("a.test.ts"), source(&["one", "two"])).unwrap();
    let path = directory.path().join("baseline.json");
    std::fs::write(
        &path,
        r#"{"schemaVersion":1,"fingerprintVersion":"vitestDedupFingerprint/v1","findings":[]}"#,
    )
    .unwrap();
    let path = path.to_str().unwrap();
    let args = ["--baseline", path];
    let (exit, _, stderr) = analyze(directory.path(), &args);
    assert_eq!(exit, 2, "{stderr}");
    assert!(stderr.contains("vitestDedupFingerprint/v1"), "{stderr}");
    assert!(stderr.contains("vitestDedupFingerprint/v3"), "{stderr}");
    assert!(stderr.contains("--update-baseline"), "{stderr}");
    let update = [&args[..], &["--update-baseline"]].concat();
    assert_eq!(analyze(directory.path(), &update).0, 0);
    assert_eq!(analyze(directory.path(), &args).0, 0);
}

/// A file whose header claims the `v3` identity must hold only its entries, and malformed
/// input stays a refusal, never a pass.
#[test]
fn a_malformed_baseline_is_refused() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("a.test.ts"), source(&["one", "two"])).unwrap();
    let path = directory.path().join("baseline.json");
    let file = |fingerprint: &str, count: u32| {
        format!(
            r#"{{"schemaVersion":1,"fingerprintVersion":"vitestDedupFingerprint/v3","findings":[{{"fingerprint":"{fingerprint}","count":{count},"rule":"r","tests":[]}}]}}"#
        )
    };
    for (body, reason) in [
        (
            file("vitestDedupFingerprint/v1:00", 1),
            "not a `vitestDedupFingerprint/v3`",
        ),
        (
            file("vitestDedupFingerprint/v3x:00", 1),
            "not a `vitestDedupFingerprint/v3`",
        ),
        (
            file("vitestDedupFingerprint/v3:00", 0),
            "accepts 0 occurrences",
        ),
        ("{".to_owned(), "failed to parse"),
    ] {
        std::fs::write(&path, body).unwrap();
        let (exit, _, stderr) = analyze(directory.path(), &["--baseline", path.to_str().unwrap()]);
        assert_eq!(exit, 2, "{stderr}");
        assert!(stderr.contains(reason), "{stderr}");
    }
}

/// Reference mode reports its Git prerequisite rather than an obsolete engine refusal.
#[test]
fn a_base_revision_requires_git() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("a.test.ts"), source(&["one"])).unwrap();
    let (exit, _, stderr) = analyze(directory.path(), &["--baseline-from-ref", "HEAD"]);
    assert_eq!(exit, 2, "{stderr}");
    assert!(stderr.contains("requires a Git repository"), "{stderr}");
}
