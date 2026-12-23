//! memory contracts for the process-level CLI contracts.
use super::*;

// =========================================================================================
// `--debug-memory`'s `"memory"` records.
//
// The instrumentation half of a memory fix: the 947 MB -> 149 MB reduction was found and
// attributed with throwaway instrumentation that was never shipped, so nothing in the tool
// measured retained bytes at all and the next regression would have to be rediscovered the
// same way. These pin the contract a budget gate reads, and the two properties that make the
// number trustworthy: the breakdown accounts for every byte of the total, and the flag adds
// records without touching the stream it joins.
// =========================================================================================

#[test]
fn the_memory_record_carries_a_breakdown_that_accounts_for_its_own_total() {
    let directory = single_file_project(
        "hooks.test.ts",
        TWO_BEFORE_EACH_HOOKS_DIFFERING_IN_A_LITERAL,
    );
    let root = directory.path();
    std::fs::write(root.join("math.test.ts"), LITERAL_ONLY_DIFFERENCE).unwrap();

    let lines = run_jsonl(root, &["--reporters", "jsonl", "--debug-memory"]);
    let records = records_of(&lines, "memory");
    assert_eq!(
        records.len(),
        1,
        "one record per measured phase, and `post-extraction` is the only phase that retains \
             IR: {lines:#?}"
    );
    let record = records[0];
    assert_eq!(record["phase"], "post-extraction");
    assert_eq!(
        record["schemaVersion"],
        vitest_dedup::reporters::JSONL_SCHEMA_VERSION
    );

    let retained = record["retainedBytes"].as_u64().unwrap();
    let tests_analyzed = record["testsAnalyzed"].as_u64().unwrap();
    assert!(
        tests_analyzed >= 4,
        "work-performed floor: a record measured over no tests proves nothing, and a budget \
             read off it would pass forever: {record}"
    );
    assert!(
        retained > 0,
        "the corpus holds titles, paths, and a hook chain; zero retained bytes would mean \
             the accounting is measuring nothing: {record}"
    );

    // `bytesPerTest` is the number a budget gate compares, so it must be exactly the quotient
    // the record's own two other numbers imply -- not a separately derived figure that could
    // drift from them.
    assert_eq!(
        record["bytesPerTest"].as_u64().unwrap(),
        retained / tests_analyzed,
        "bytesPerTest must equal retainedBytes / testsAnalyzed: {record}"
    );

    assert_memory_breakdown(record, retained);
}

/// The record's counts must be the same counts every other surface of this tool reports, or a
/// gate reading `bytesPerTest` is dividing by a denominator nothing else agrees with.
#[test]
fn the_memory_record_agrees_with_the_summary_about_what_was_analyzed() {
    let directory = single_file_project("math.test.ts", LITERAL_ONLY_DIFFERENCE);
    let root = directory.path();
    std::fs::write(root.join("clean.test.ts"), CLEAN_TESTS).unwrap();

    let lines = run_jsonl(root, &["--reporters", "jsonl", "--debug-memory"]);
    let record = records_of(&lines, "memory")[0];
    let summary = lines.last().unwrap();
    assert_eq!(summary["type"], "summary");

    assert_eq!(
        record["testsAnalyzed"], summary["testsAnalyzed"],
        "two numbers named `testsAnalyzed` on one stream must be the same number: {lines:#?}"
    );
    assert_eq!(
        record["filesAnalyzed"], summary["filesAnalyzed"],
        "same for `filesAnalyzed`: {lines:#?}"
    );
    assert!(
        record["declarationsRetained"].as_u64().unwrap()
            >= record["testsAnalyzed"].as_u64().unwrap(),
        "every executable declaration is a retained `TestCase`, and suites add more: {record}"
    );
}

/// Both notices must ride on the record, because both say how to read a number beside them.
///
/// There is deliberately **no assertion ordering `retainedBytes` against `peakRssBytes`**.
/// This test used to require retained to be below peak, on the theory that peak bounds it from
/// above. It does not: `retainedBytes` sums collection *capacity*, and pages that were
/// reserved and never written are not resident, so a capacity-counted total can legitimately
/// exceed a high-water mark of resident pages. The ordering held on every corpus measured so
/// far, which is exactly what made it a latent way to reject a valid measurement rather than a
/// live failure. `peakRssNotice` is what the record has instead, and asserting it is here is
/// the point of this test.
#[test]
fn the_memory_record_says_how_to_read_peak_rss_and_shared_text() {
    let directory = single_file_project("math.test.ts", LITERAL_ONLY_DIFFERENCE);
    let root = directory.path();

    let lines = run_jsonl(root, &["--reporters", "jsonl", "--debug-memory"]);
    let record = records_of(&lines, "memory")[0];

    let notice = record["peakRssNotice"].as_str().unwrap();
    assert!(
        notice.contains("high-water mark") && notice.contains("neither direction"),
        "the record must say what peak RSS is, in the record -- a process high-water mark that \
             bounds retained bytes in neither direction: two external reviewers have already read \
             it as though it were the retained figure: {record}"
    );
    assert!(
        record["sharedTextAttribution"].as_str().unwrap().len() > 20,
        "the record must say how shared text is charged: {record}"
    );

    // `null` on a platform with no reader wired up; a number everywhere this project's CI
    // actually runs the binary. Read and type-checked, not ordered against anything.
    assert!(
        record["peakRssBytes"].is_null() || record["peakRssBytes"].as_u64().is_some(),
        "peakRssBytes must be a non-negative integer or null: {record}"
    );
}

#[test]
fn debug_memory_is_purely_additive_to_the_stream_it_joins() {
    let ((code_off, stdout_off), (code_on, stdout_on)) = jsonl_with_and_without("--debug-memory");

    assert!(
        !stdout_off.contains("\"type\":\"memory\""),
        "the default stream must not carry a record kind nobody asked for: {stdout_off}"
    );
    let on_without_records: String = stdout_on
        .lines()
        .filter(|line| !line.contains("\"type\":\"memory\""))
        .map(|line| format!("{line}\n"))
        .collect();
    assert_eq!(
        on_without_records, stdout_off,
        "with the memory records removed, the flagged stream must be byte-identical to the \
             default one -- the flag adds records, it never edits or reorders the ones that were \
             already there"
    );
    assert_eq!(
        code_on, code_off,
        "an output flag must not move the exit code"
    );
}

/// Both stream-riding flags at once: neither may disturb the other's records, and the memory
/// record comes first so a consumer sees it before the corpus-sized record stream.
#[test]
fn debug_memory_and_emit_test_fingerprints_compose() {
    let directory = single_file_project("math.test.ts", LITERAL_ONLY_DIFFERENCE);
    let root = directory.path();

    let (_, both, _) = run_cli(
        root,
        &[
            "--reporters",
            "jsonl",
            "--debug-memory",
            "--emit-test-fingerprints",
        ],
    );
    let (_, fingerprints_only, _) =
        run_cli(root, &["--reporters", "jsonl", "--emit-test-fingerprints"]);

    let both_without_memory: String = both
        .lines()
        .filter(|line| !line.contains("\"type\":\"memory\""))
        .map(|line| format!("{line}\n"))
        .collect();
    assert_eq!(
        both_without_memory, fingerprints_only,
        "each flag's records must be independent of the other's: {both}"
    );
    assert!(
        both.lines().next().unwrap().contains("\"type\":\"memory\""),
        "the memory record describes a phase that is over before any other record could be \
             written, and is emitted first: {both}"
    );
}

#[test]
fn debug_memory_without_a_jsonl_reporter_is_rejected_rather_than_silently_ignored() {
    let directory = single_file_project("math.test.ts", LITERAL_ONLY_DIFFERENCE);
    let root = directory.path();

    for arguments in [
        vec!["--debug-memory"],
        vec!["--reporters", "terminal", "--debug-memory"],
        vec!["--reporters", "json", "--debug-memory"],
        vec!["--reporters", "html,sarif", "--debug-memory"],
    ] {
        let (code, stdout, stderr) = run_cli(root, &arguments);
        assert_eq!(
            code,
            Some(ExitCode::OperationalError.code()),
            "`--debug-memory` with no `jsonl` reporter has nowhere to put its records; \
                 producing none of them and exiting 0 is the silent-success failure this project \
                 refuses. args={arguments:?} stdout={stdout} stderr={stderr}"
        );
        assert!(
            stderr.contains("--debug-memory"),
            "the message must name the flag that was rejected, not its sibling: {stderr}"
        );
    }
}
