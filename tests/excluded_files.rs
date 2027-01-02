//! Every file excluded from comparison is listable by machine and summarized by reason.
//!
//! Each scenario builds a small project at run time, runs the binary, and compares the `json`
//! report, the `jsonl` stream and the terminal histogram. A clean control file sits in every
//! project, so a reason that fired on the wrong file fails the listing.

use serde_json::Value;
use std::path::Path;
use vitest_dedup::model::ExclusionReason;

const CLEAN: &str =
    "import { test, expect } from 'vitest';\ntest('clean', () => { expect(3).toBe(3); });\n";

/// One run of the binary: the JSON document, the JSONL records and stderr.
struct Run {
    /// The analyzed directory as given and as canonicalized: neither may appear in a report.
    roots: Vec<String>,
    json: Value,
    json_text: String,
    jsonl: Vec<Value>,
    jsonl_text: String,
    stderr: String,
}

/// Writes `contents` to `name` under `root`, creating parents.
fn write(root: &Path, name: &str, contents: impl AsRef<[u8]>) {
    let path = root.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, contents).unwrap();
}

/// Read one JSON report without forcing JavaScript title code units into Rust Unicode strings.
fn json_report(root: &Path, flags: &[&str]) -> String {
    json_report_with_exit(root, flags, &[0, 1])
}

/// A refusal scenario must name its operational exit instead of accepting any child failure.
fn json_report_with_exit(root: &Path, flags: &[&str], exits: &[i32]) -> String {
    let output = tempfile::tempdir().unwrap();
    let prefix = output.path().join("report");
    let json_run = assert_cmd::Command::cargo_bin("vitest-dedup")
        .unwrap()
        .arg(root)
        .args(["--reporters", "json", "--no-metrics", "--output"])
        .arg(&prefix)
        .args(flags)
        .output()
        .unwrap();
    assert!(
        json_run
            .status
            .code()
            .is_some_and(|code| exits.contains(&code)),
        "{json_run:?}"
    );
    std::fs::read_to_string(prefix.with_extension("json")).unwrap()
}

/// Runs the binary over `root` with the JSON reporter, then again with JSONL.
fn analyze(root: &Path, flags: &[&str]) -> Run {
    analyze_with_exit(root, flags, &[0, 1])
}

/// Read both report surfaces only after each process satisfies the fixture's exit contract.
fn analyze_with_exit(root: &Path, flags: &[&str], exits: &[i32]) -> Run {
    let json_text = json_report_with_exit(root, flags, exits);
    let jsonl_run = assert_cmd::Command::cargo_bin("vitest-dedup")
        .unwrap()
        .arg(root)
        .args(["--reporters", "jsonl", "--no-metrics"])
        .args(flags)
        .output()
        .unwrap();
    assert!(
        jsonl_run
            .status
            .code()
            .is_some_and(|code| exits.contains(&code)),
        "{jsonl_run:?}"
    );
    let jsonl_text = String::from_utf8(jsonl_run.stdout).unwrap();
    let json: Value = serde_json::from_str(&json_text).unwrap();
    census::observe(&json);
    let mut roots = vec![root.to_string_lossy().into_owned()];
    roots.push(
        std::fs::canonicalize(root)
            .unwrap()
            .to_string_lossy()
            .into_owned(),
    );
    Run {
        roots,
        json,
        json_text,
        jsonl: jsonl_text
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect(),
        jsonl_text,
        stderr: String::from_utf8_lossy(&jsonl_run.stderr).into_owned(),
    }
}

/// What one excluded file must look like.
struct Expect {
    path: &'static str,
    reason: &'static str,
    others: &'static [&'static str],
    excluded: u64,
    total: u64,
}

/// Asserts the JSON list, the JSONL records, the summary and the histogram all agree with
/// `expected`, and that the run is incomplete.
fn assert_listed(run: &Run, expected: &[Expect]) {
    let listed = run.json["excludedFiles"].as_array().unwrap();
    assert_eq!(
        listed.len(),
        expected.len(),
        "{:#}",
        run.json["excludedFiles"]
    );
    for (entry, want) in listed.iter().zip(expected) {
        assert_entry(run, entry, want);
    }
    let last = assert_jsonl(run, expected, listed);
    assert_eq!(last + 1, run.jsonl.len());
    assert_summary(run, expected);
    assert_histogram(run, expected);
    // `blindFiles` and `everyTestExcluded` are one definition of the same fact.
    let every = listed
        .iter()
        .filter(|e| e["everyTestExcluded"] == true)
        .count();
    assert_eq!(run.json["blindFiles"], every);
}

/// The entry for a file that a nested runner keeps from being compared: the one test the runner
/// registers is left out as `registered-elsewhere`.
fn nested_runner(path: &'static str) -> Expect {
    Expect {
        path,
        reason: "registered-elsewhere",
        others: &[],
        excluded: 1,
        total: 1,
    }
}

/// A scenario: files to write, flags, and the expected listing.
fn scenario(files: &[(&str, &str)], flags: &[&str], expected: &[Expect]) {
    scenario_with_exit(files, flags, expected, &[0, 1]);
}

/// A scenario with an explicit exit population for intentionally refused discovery.
fn scenario_with_exit(files: &[(&str, &str)], flags: &[&str], expected: &[Expect], exits: &[i32]) {
    let directory = tempfile::tempdir().unwrap();
    write(directory.path(), "clean.test.ts", CLEAN);
    for (name, contents) in files {
        write(directory.path(), name, contents);
    }
    let run = analyze_with_exit(directory.path(), flags, exits);
    assert_listed(&run, expected);
}

const OPTS_HELPER: &str = "import { test, expect } from 'vitest';\nexport function run() { test('a', { timeout: 5 }, () => { expect(1).toBe(1); }); }\n";
const WITH: &str = "import { test } from 'vitest';\nwith ({}) { test('w', () => {}); }\n";
const DYNAMIC: &str = "import { test, expect } from 'vitest';\nconst n = Math.random();\ntest(`d ${n}`, () => { expect(1).toBe(1); });\n";

/// How one owned fixture is excluded: what `tests/fixtures/owned-exclusions.json` pins for it.
#[derive(serde::Deserialize, serde::Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct Pinned {
    reason: String,
    other_reasons: Vec<String>,
    tests_excluded: u64,
}

#[path = "excluded_files/cases1.rs"]
mod cases1;
#[path = "excluded_files/cases2.rs"]
mod cases2;
#[path = "excluded_files/cases3.rs"]
mod cases3;
#[path = "excluded_files/cases4.rs"]
mod cases4;
#[path = "excluded_files/cases5.rs"]
mod cases5;
#[path = "excluded_files/cases6.rs"]
mod cases6;

#[path = "excluded_files/census.rs"]
mod census;

#[path = "excluded_files/limits.rs"]
mod limits;

/// JSONL retains the exact excluded-file entries and their stream ordering.
fn assert_jsonl(run: &Run, expected: &[Expect], listed: &[Value]) -> usize {
    // JSONL carries the same entries as records, after the findings and before the summary.
    let records: Vec<&Value> = run
        .jsonl
        .iter()
        .filter(|record| record["type"] == "excluded-file")
        .collect();
    assert_eq!(records.len(), expected.len(), "{}", run.jsonl_text);
    for (record, entry) in records.iter().zip(listed) {
        let mut record = (*record).clone();
        let object = record.as_object_mut().unwrap();
        assert_eq!(object.remove("type").unwrap(), "excluded-file");
        assert_eq!(object.remove("schemaVersion").unwrap(), "0.1");
        assert!(object.remove("contentNotice").unwrap().is_string());
        assert_eq!(&record, entry);
    }
    let types: Vec<&str> = run
        .jsonl
        .iter()
        .map(|record| record["type"].as_str().unwrap())
        .collect();
    let last = types.len() - 1;
    assert_eq!(types[last], "summary", "{types:?}");
    let first_excluded = types.iter().position(|t| *t == "excluded-file").unwrap();
    assert!(
        types[first_excluded..last]
            .iter()
            .all(|t| *t == "excluded-file"),
        "excluded-file records are contiguous and precede the summary: {types:?}"
    );
    last
}

/// Summary populations agree with the independently listed expectations.
fn assert_summary(run: &Run, expected: &[Expect]) {
    // Summary: exact totals, and the JSON and JSONL summaries agree.
    let summary = &run.json["exclusions"];
    assert_eq!(summary["files"], expected.len(), "{summary}");
    assert_eq!(
        summary["tests"],
        expected.iter().map(|e| e.excluded).sum::<u64>(),
        "{summary}"
    );
    assert_eq!(summary["omitted"], 0);
    assert_eq!(&run.jsonl.last().unwrap()["exclusions"], summary);
    // A listed file always implies an incomplete run.
    assert_eq!(run.json["incomplete"], true, "{}", run.stderr);
}

/// Every expected primary reason has its corresponding terminal histogram row.
fn assert_histogram(run: &Run, expected: &[Expect]) {
    let summary = &run.json["exclusions"];
    // The histogram names each primary reason with its file and test counts.
    for want in expected {
        let tally = summary["reasons"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["reason"] == want.reason)
            .unwrap_or_else(|| panic!("{} missing from {summary}", want.reason));
        let files = tally["files"].as_u64().unwrap();
        let tests = tally["tests"].as_u64().unwrap();
        // It excludes no test, so it has a line of its own rather than a histogram row.
        if want.reason == "incomplete-trace" {
            assert_eq!(tests, 0);
            assert!(
                run.stderr.contains(&format!(
                    "{files} file(s) hold a test with an incomplete trace"
                )),
                "{}",
                run.stderr
            );
            continue;
        }
        let line = run
            .stderr
            .lines()
            .find(|line| line.trim_start().starts_with(want.reason))
            .unwrap_or_else(|| panic!("{} not in the histogram:\n{}", want.reason, run.stderr));
        assert!(
            line.contains(&format!("{files} file(s)"))
                && line.contains(&format!("{tests} test(s)")),
            "{line}"
        );
    }
    assert!(
        run.stderr.contains("--reporters json") && run.stderr.contains("--reporters jsonl"),
        "the histogram says where the full list is:\n{}",
        run.stderr
    );
}

/// A single report entry retains paths, counts, detail and competing reasons.
fn assert_entry(run: &Run, entry: &Value, want: &Expect) {
    // No entry quotes where the project lives: the report must not depend on the checkout.
    for root in &run.roots {
        // The decoded text, not its JSON spelling, where a Windows backslash is doubled.
        for field in ["path", "detail"] {
            assert!(
                !entry[field].as_str().unwrap().contains(root.as_str()),
                "{root} leaked into {entry}"
            );
        }
    }
    assert_eq!(entry["path"], want.path, "{entry}");
    assert_eq!(entry["reason"], want.reason, "{entry}");
    assert_eq!(
        entry["otherReasons"],
        serde_json::json!(want.others),
        "{entry}"
    );
    assert_eq!(entry["testsExcluded"], want.excluded, "{entry}");
    assert_eq!(entry["testsTotal"], want.total, "{entry}");
    assert_eq!(
        entry["everyTestExcluded"],
        want.total > 0 && want.excluded == want.total,
        "{entry}"
    );
    assert!(
        !entry["detail"].as_str().unwrap().is_empty(),
        "a reason always carries its sentence: {entry}"
    );
}
