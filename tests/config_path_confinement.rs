//! Paths named by Vitest and TypeScript configuration stay inside the analysis root.
//!
//! Each scenario runs the binary over a root that has a sibling directory outside it. The
//! configuration either points at the sibling (refused: the run is incomplete and says why) or at a
//! directory inside the root (the control: complete, no refusal). The two differ in one path, so a
//! fix that refused everything, or that stopped reading configuration, fails the control.

use std::fs;
use std::path::{Path, PathBuf};

const TESTS: &str = "import { expect, test } from 'vitest'\n\
test('adds two numbers', () => { expect(1 + 2).toBe(3) })\n\
test('sums the same pair again', () => { expect(1 + 2).toBe(3) })\n";

const REFUSAL: &str = "outside the analysis root";

/// What the binary reported for one run.
struct Outcome {
    incomplete: bool,
    tests: u64,
    stderr: String,
    /// The raw summary record, so a failed assertion shows the causes the run reported.
    summary: String,
    /// Every record the run wrote, for the same reason.
    records: String,
}

/// A root with a sibling `outside` directory, both under one temporary directory.
struct Layout {
    _guard: tempfile::TempDir,
    root: PathBuf,
    outside: PathBuf,
}

/// Creates the layout with the duplicate-pair test file in the root.
fn layout() -> Layout {
    let guard = tempfile::tempdir().unwrap();
    let root = guard.path().join("root");
    let outside = guard.path().join("outside");
    write(&root, "arith.test.ts", TESTS);
    fs::create_dir_all(&outside).unwrap();
    Layout {
        _guard: guard,
        root,
        outside,
    }
}

/// Moves the duplicate-pair test file from the root into `pkg/`, where a project scoped to `pkg`
/// governs it.
fn move_tests_into_pkg(layout: &Layout) {
    fs::remove_file(layout.root.join("arith.test.ts")).unwrap();
    write(&layout.root, "pkg/arith.test.ts", TESTS);
}

/// Writes `contents` to `name` under `directory`, creating parents.
fn write(directory: &Path, name: &str, contents: &str) {
    let path = directory.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

/// Runs the analyzer over `root` and reads the summary record.
fn run(root: &Path) -> Outcome {
    let output = assert_cmd::Command::cargo_bin("vitest-dedup")
        .unwrap()
        .arg(root)
        .args(["--reporters", "jsonl", "--no-metrics"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let summary = stdout
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .find(|record| record["type"] == "summary")
        .unwrap_or_else(|| panic!("no summary record: {stdout}"));
    Outcome {
        incomplete: summary["incomplete"].as_bool().unwrap(),
        tests: summary["testsAnalyzed"].as_u64().unwrap(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        summary: summary.to_string(),
        records: stdout.into_owned(),
    }
}

/// The run refused a path: incomplete, the tests still extracted, and the reason on stderr.
fn assert_refused(outcome: &Outcome, why: &str) {
    assert!(
        outcome.incomplete,
        "{why}: expected an incomplete run\n{}\nsummary: {}\nrecords:\n{}",
        outcome.stderr, outcome.summary, outcome.records
    );
    assert_eq!(
        outcome.tests, 2,
        "{why}: {}\nsummary: {}",
        outcome.stderr, outcome.summary
    );
    assert!(
        outcome.stderr.contains(REFUSAL),
        "{why}: no refusal on stderr\n{}",
        outcome.stderr
    );
}

/// The run read its configuration: complete, no refusal anywhere.
fn assert_kept(outcome: &Outcome, why: &str) {
    assert!(
        !outcome.incomplete,
        "{why}: expected a complete run\n{}\nsummary: {}",
        outcome.stderr, outcome.summary
    );
    assert_eq!(
        outcome.tests, 2,
        "{why}: {}\nsummary: {}",
        outcome.stderr, outcome.summary
    );
    assert!(
        !outcome.stderr.contains(REFUSAL),
        "{why}: {}",
        outcome.stderr
    );
}

/// Create one owned link; unavailable privileges are explicit test metadata, never a pass.
fn symlink(target: &Path, link: &Path) {
    #[cfg(unix)]
    let created = std::os::unix::fs::symlink(target, link);
    #[cfg(windows)]
    let created = if target.is_dir() {
        std::os::windows::fs::symlink_dir(target, link)
    } else {
        std::os::windows::fs::symlink_file(target, link)
    };
    created.expect("cannot create the test's owned symlink");
}

/// `path` spelled for a JavaScript string literal.
fn js(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

const PROJECT: &str = "export default { test: { name: 'pkg' } };\n";

/// Every setting an inline project can inherit, spelled out so nothing depends on the base file.
const EXPLICIT_SETTINGS: &str = "name: 'p', globals: false, environment: 'node', \
include: ['**/*.test.ts'], exclude: [], includeSource: [], \
benchmark: { include: [], exclude: [], includeSource: [] }, typecheck: { enabled: false }";

#[path = "config_path_confinement/scenarios1.rs"]
mod scenarios1;
#[path = "config_path_confinement/scenarios2.rs"]
mod scenarios2;
#[path = "config_path_confinement/scenarios3.rs"]
mod scenarios3;
