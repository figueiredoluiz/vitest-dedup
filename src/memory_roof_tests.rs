//! Deterministic end-to-end memory admission controls, independent of host process residency.

use super::*;
use std::ffi::OsString;
use std::path::Path;

#[path = "../tests/support/git.rs"]
mod fixture_git;

/// The changed scope counts against retained memory while the RSS limit stays process-wide.
#[test]
fn changed_paths_share_the_extraction_roof() {
    let args = ParsedArgs::parse_from(["vitest-dedup", "--max-memory", "1"]).unwrap();
    let mib = 1024 * 1024;
    let roof = memory_roof(&args, mib - 8);
    assert!(!roof.exceeded_with_heap(8, || Some((mib + mib / 2) as u64)));
    assert!(roof.exceeded_with_heap(9, || None));
}

/// Run the real pipeline while controlling only the OS residency reading.
fn analyze(
    root: &Path,
    reporters: &str,
    flags: &[&str],
    resident: impl FnMut() -> Option<u64>,
) -> (ExitCode, serde_json::Value) {
    let output = tempfile::tempdir().unwrap();
    let prefix = output.path().join("report");
    let mut args = vec![
        OsString::from("vitest-dedup"),
        root.as_os_str().to_owned(),
        OsString::from("--reporters"),
        OsString::from(reporters),
        OsString::from("--no-metrics"),
        OsString::from("--output"),
        prefix.as_os_str().to_owned(),
    ];
    args.extend(flags.iter().map(OsString::from));
    let code = run_with_engine(
        ParsedArgs::parse_from(args).unwrap(),
        resident,
        vitest_dedup::corpus::Engine::default(),
    )
    .unwrap();
    let report = std::fs::read_to_string(prefix.with_extension("json")).unwrap();
    (code, serde_json::from_str(&report).unwrap())
}

/// Write one owned nontrivial duplicate-retention test per file in discovery order.
fn write_tree(root: &Path, files: usize) {
    for file in 0..files {
        std::fs::write(
            root.join(format!("{file}.test.ts")),
            format!("import {{test,expect}} from 'vitest'; test('case {file}',()=>{{expect(1).toBe(1)}});"),
        ).unwrap();
    }
}

/// Boundary controls inspect findings with the engine's fingerprint label.
#[test]
fn memory_boundary_harness_reads_the_engine_findings() {
    let root = tempfile::tempdir().unwrap();
    write_tree(root.path(), 2);
    let (_, report) = analyze(root.path(), "json", &["--no-memory-cap"], || {
        panic!("uncapped sampling")
    });
    assert_eq!(report["testsAnalyzed"], 2);
    assert_eq!(report["filesAnalyzed"], 2);
    let findings = report["findings"].as_array().unwrap();
    assert!(!findings.is_empty());
    let prefix = "vitestDedupFingerprint/v3:";
    assert!(findings
        .iter()
        .all(|f| f["fingerprint"].as_str().unwrap().starts_with(prefix)));
}

/// RSS alone selects a prefix, whose findings equal an uncapped run over exactly that prefix.
#[test]
fn rss_stops_only_at_a_whole_file_boundary() {
    let full = tempfile::tempdir().unwrap();
    write_tree(full.path(), 4);
    let mut samples = 0;
    let (code, truncated) = analyze(
        full.path(),
        "json",
        &["--max-memory", "64", "--fail-on-incomplete=limits"],
        || {
            samples += 1;
            Some(if samples == 2 {
                96 * 1024 * 1024 + 1
            } else {
                0
            })
        },
    );
    assert_eq!(samples, 2);
    assert_eq!(code, ExitCode::OperationalError);
    assert_eq!(truncated["filesAnalyzed"], 2);
    assert_eq!(truncated["testsAnalyzed"], 2);
    assert_eq!(truncated["incompleteCauses"]["filesOverMemoryBudget"], 2);
    assert_eq!(truncated["incomplete"], true);
    let prefix = tempfile::tempdir().unwrap();
    write_tree(prefix.path(), 2);
    let (_, exact) = analyze(prefix.path(), "json", &["--no-memory-cap"], || {
        panic!("uncapped sampling")
    });
    assert_eq!(exact["incomplete"], false);
    for field in ["findings", "testsAnalyzed", "filesAnalyzed"] {
        assert_eq!(truncated[field], exact[field], "{field}");
    }
    assert!(!exact["findings"].as_array().unwrap().is_empty());
    let (_, complete) = analyze(full.path(), "json", &["--max-memory", "64"], || None);
    assert_eq!(complete["filesAnalyzed"], 4);
    assert_eq!(complete["incomplete"], false);
}

/// Exact-threshold residency admits all files; a high final boundary omits nothing.
#[test]
fn equal_residency_and_a_last_file_crossing_do_not_claim_omissions() {
    let root = tempfile::tempdir().unwrap();
    write_tree(root.path(), 2);
    let (_, equal) = analyze(root.path(), "json", &["--max-memory", "64"], || {
        Some(96 * 1024 * 1024)
    });
    assert_eq!(equal["filesAnalyzed"], 2);
    assert_eq!(equal["incomplete"], false);
    let prefix = tempfile::tempdir().unwrap();
    write_tree(prefix.path(), 1);
    let (_, last) = analyze(prefix.path(), "json", &["--max-memory", "64"], || {
        Some(u64::MAX)
    });
    assert_eq!(last["filesAnalyzed"], 1);
    assert_eq!(last["incomplete"], false);
}

/// HTML source accounting is still enforced even when residency cannot be measured.
#[test]
fn source_retained_for_html_counts_against_the_budget() {
    let root = tempfile::tempdir().unwrap();
    let padding = format!("// {}\n", "x".repeat(200_000));
    for file in 0..10 {
        std::fs::write(
            root.path().join(format!("f{file}.test.ts")),
            format!("import {{ test, expect }} from 'vitest';\n{padding}test('case {file}', () => {{ expect({file}).toBe({file}); }});\n"),
        ).unwrap();
    }
    let (_, json) = analyze(root.path(), "json", &["--max-memory", "1"], || None);
    assert_eq!(json["filesAnalyzed"], 10);
    assert_eq!(json["testsAnalyzed"], 10);
    assert_eq!(json["incompleteCauses"]["filesOverMemoryBudget"], 0);
    assert_eq!(json["incomplete"], false, "{json}");
    let (_, html) = analyze(root.path(), "json,html", &["--max-memory", "1"], || None);
    // Five source texts fit below one MiB along with this fixture's small engine state; the
    // sixth crosses it and the next file boundary withholds the four remaining files. Counting
    // the text twice would stop after three, which the former `> 0` assertion accepted.
    assert_eq!(html["filesAnalyzed"], 6, "{html}");
    assert_eq!(html["testsAnalyzed"], 6);
    assert_eq!(html["incompleteCauses"]["filesOverMemoryBudget"], 4);
    assert_eq!(html["incomplete"], true);
}

/// Imported runner source retained for HTML is charged once whichever file sorts first.
#[test]
fn a_test_file_retained_as_a_helper_is_charged_once() {
    for (runner, caller) in [("b", "a"), ("a", "b")] {
        let root = tempfile::tempdir().unwrap();
        let padding = format!("// {}\n", "x".repeat(600_000));
        std::fs::write(
            root.path().join(format!("{caller}.test.ts")),
            format!("import {{ run }} from './{runner}.test';\nrun();\n"),
        )
        .unwrap();
        std::fs::write(root.path().join(format!("{runner}.test.ts")), format!("import {{ test, expect }} from 'vitest';\n{padding}export function run() {{ test('runner', () => {{ expect(1).toBe(1); }}); }}\n")).unwrap();
        std::fs::write(
            root.path().join("c.test.ts"),
            "import { test, expect } from 'vitest';\ntest('last', () => { expect(2).toBe(2); });\n",
        )
        .unwrap();
        let (_, html) = analyze(root.path(), "json,html", &["--max-memory", "1"], || None);
        assert_eq!(html["filesAnalyzed"], 3, "{runner}: {html}");
        // The inventory also records the helper declaration's refused registration site.
        assert_eq!(html["testsAnalyzed"], 3, "{runner}: {html}");
        assert_eq!(html["unresolvedTests"], 1);
        assert_eq!(html["incompleteCauses"]["filesOverMemoryBudget"], 0);
    }
}

/// The historical pass samples RSS too; a partial baseline must not accept unseen findings.
#[test]
fn rss_stops_the_historical_pass_before_it_accepts_unseen_duplicates() {
    let root = tempfile::tempdir().unwrap();
    write_tree(root.path(), 4);
    initialize_git_fixture(root.path());
    let flags = ["--max-memory", "64", "--baseline-from-ref", "HEAD"];
    let mut samples = 0;
    let (_, partial) = analyze(root.path(), "json", &flags, || {
        samples += 1;
        Some(if samples == 1 { u64::MAX } else { 0 })
    });
    assert_eq!(samples, 4, "one base file plus three current boundaries");
    assert_eq!(partial["filesAnalyzed"], 4);
    assert_eq!(partial["testsAnalyzed"], 4);
    let new_findings = partial["findings"].as_array().unwrap();
    assert!(!new_findings.is_empty());
    assert!(new_findings
        .iter()
        .all(|finding| finding["baselined"] == false));
    let (_, complete) = analyze(root.path(), "json", &flags, || None);
    let accepted = complete["findings"].as_array().unwrap();
    assert_eq!(accepted.len(), new_findings.len());
    assert!(accepted.iter().all(|finding| finding["baselined"] == true));
    assert_persistent_historical_residency(root.path());
}

/// The engine's retained titles stop later files even without an OS RSS sample: 400 titles
/// just under the text limit retain more than the 1 MiB budget.
#[test]
fn retained_heap_stops_at_a_whole_file_boundary_without_rss() {
    const TESTS: usize = 400;
    let root = tempfile::tempdir().unwrap();
    write_tree(root.path(), 3);
    let title = "0".repeat(4_000);
    let tests: String = (0..TESTS)
        .map(|index| format!("test('{index}{title}',()=>expect(1).toBe(1));\n"))
        .collect();
    let source = format!("import {{test,expect}} from 'vitest';{tests}");
    std::fs::write(root.path().join("0.test.ts"), &source).unwrap();
    let (code, partial) = analyze(
        root.path(),
        "json",
        &["--max-memory", "1", "--fail-on-incomplete=limits"],
        || None,
    );
    assert_eq!(code, ExitCode::OperationalError);
    assert_eq!(partial["filesAnalyzed"], 1);
    assert_eq!(partial["testsAnalyzed"], TESTS);
    assert_eq!(partial["incompleteCauses"]["filesOverMemoryBudget"], 2);
    assert_eq!(partial["incomplete"], true);
    let prefix = tempfile::tempdir().unwrap();
    std::fs::write(prefix.path().join("0.test.ts"), source).unwrap();
    let (_, expected) = analyze(prefix.path(), "json", &["--no-memory-cap"], || {
        panic!("disabled budget sampled RSS")
    });
    assert!(!expected["findings"].as_array().unwrap().is_empty());
    assert_eq!(partial["findings"], expected["findings"]);
    let (_, full) = analyze(root.path(), "json", &["--no-memory-cap"], || {
        panic!("disabled budget sampled RSS")
    });
    assert_eq!(full["filesAnalyzed"], 3);
    assert_eq!(full["testsAnalyzed"], TESTS + 2);
    assert_eq!(full["incomplete"], false);
}

/// Seed an owned baseline with the common isolated Git command policy.
fn initialize_git_fixture(root: &Path) {
    for args in [
        &["init", "-q", "-b", "main"][..],
        &["config", "user.email", "test@example.com"],
        &["config", "user.name", "Test"],
        &["add", "."],
        &["commit", "-qm", "test(memory): initialize owned fixture"],
    ] {
        let output = fixture_git::command(root).args(args).output().unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

/// Residency already spent on the baseline remains part of the current pass's ceiling.
fn assert_persistent_historical_residency(root: &Path) {
    // Residency from the historical pass remains part of the current process ceiling.
    let mut persistent_samples = 0;
    let (code, resident) = analyze(
        root,
        "json",
        &[
            "--max-memory",
            "64",
            "--baseline-from-ref",
            "HEAD",
            "--fail-on-incomplete=limits",
        ],
        || {
            persistent_samples += 1;
            Some(96 * 1024 * 1024 + 1)
        },
    );
    assert_eq!(persistent_samples, 2, "one boundary in each pass");
    assert_eq!(code, ExitCode::OperationalError);
    assert_eq!(resident["filesAnalyzed"], 1);
    assert_eq!(resident["testsAnalyzed"], 1);
    assert_eq!(resident["incomplete"], true);
    assert_eq!(resident["incompleteCauses"]["filesOverMemoryBudget"], 3);
    let prefix = tempfile::tempdir().unwrap();
    write_tree(prefix.path(), 1);
    let (_, exact) = analyze(prefix.path(), "json", &["--no-memory-cap"], || {
        panic!("uncapped sampling")
    });
    assert_eq!(resident["findings"], exact["findings"]);
}
