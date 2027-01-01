//! hooks contracts for the process-level CLI contracts.
use super::*;

/// Hook body evidence distinguishes literal values independently of effect eligibility.
#[test]
fn two_before_each_hooks_differing_only_in_a_literal_share_structural_and_differ_in_alpha() {
    let directory = single_file_project(
        "hooks.test.ts",
        TWO_BEFORE_EACH_HOOKS_DIFFERING_IN_A_LITERAL,
    );
    let root = directory.path();

    let lines = run_jsonl(root, &["--reporters", "jsonl", "--emit-test-fingerprints"]);
    let hooks = sorted_by_line(records_of(&lines, "hook"));
    assert_eq!(
        hooks.len(),
        2,
        "one record per beforeEach declaration: {lines:#?}"
    );
    let (outer, inner) = (hooks[0], hooks[1]);

    assert_eq!(outer["kind"], "beforeEach");
    assert_eq!(inner["kind"], "beforeEach");
    assert_eq!(
        record_view(outer, "structural"),
        record_view(inner, "structural"),
        "literal values are collapsed to their kind in `structural`, so a pair of hook \
             bodies differing only in the connected replica's name must share it: {outer} / \
             {inner}"
    );
    assert_ne!(
        record_view(outer, "alpha"),
        record_view(inner, "alpha"),
        "`alpha` preserves literal values, so this pair must differ in it -- if it does \
             not, `redundant-hook`'s own alpha-equality check could never distinguish this \
             fixture's claim from a genuine redundancy: {outer} / {inner}"
    );
}

#[test]
fn hook_records_appear_only_with_the_flag_and_precede_every_test_record_and_finding() {
    let directory = single_file_project("hooks.test.ts", TWO_REDUNDANT_BEFORE_EACH_HOOKS);
    let root = directory.path();

    let (_, stdout_off, _) = run_cli(root, &["--reporters", "jsonl"]);
    assert!(
        !stdout_off.contains("\"type\":\"hook\""),
        "the default stream must not carry a record kind nobody asked for: {stdout_off}"
    );

    let lines = run_jsonl(root, &["--reporters", "jsonl", "--emit-test-fingerprints"]);
    assert_eq!(records_of(&lines, "hook").len(), 2, "{lines:#?}");
    assert_eq!(records_of(&lines, "test").len(), 2, "{lines:#?}");
    let findings = records_of(&lines, "finding");
    assert_eq!(findings.len(), 1, "{lines:#?}");
    assert_eq!(findings[0]["rule"], "redundant-hook");

    let last_hook = lines.iter().rposition(|line| line["type"] == "hook");
    let first_test = lines.iter().position(|line| line["type"] == "test");
    let last_test = lines
        .iter()
        .rposition(|line| line["type"] == "test")
        .unwrap();
    let first_finding = lines
        .iter()
        .position(|line| line["type"] == "finding")
        .unwrap();
    assert!(last_test < first_finding, "{lines:#?}");
    assert!(
        last_hook < first_test,
        "every hook record must precede every test record, which itself precedes every \
             finding: {lines:#?}"
    );
}

#[test]
fn a_hook_record_carries_exactly_its_documented_fields_and_nothing_from_a_test_record() {
    let directory = single_file_project(
        "hooks.test.ts",
        BEFORE_EACH_AND_AFTER_EACH_WITH_IDENTICAL_BODIES,
    );
    let root = directory.path();

    let lines = run_jsonl(root, &["--reporters", "jsonl", "--emit-test-fingerprints"]);
    let hook = records_of(&lines, "hook")[0];
    let object = hook.as_object().expect("a hook record is a JSON object");
    let mut actual: Vec<&str> = object.keys().map(String::as_str).collect();
    actual.sort_unstable();
    let expected: &[&str] = if hook["engine"] == "owned" {
        &[
            "column",
            "comparisonKeys",
            "contentNotice",
            "engine",
            "kind",
            "line",
            "path",
            "schemaVersion",
            "truncatedFields",
            "type",
            "views",
        ]
    } else {
        &[
            "alpha",
            "behavior",
            "column",
            "contentNotice",
            "kind",
            "line",
            "path",
            "schemaVersion",
            "structural",
            "trivial",
            "truncatedFields",
            "type",
        ]
    };
    assert_eq!(
        actual, expected,
        "a hook record must carry exactly these fields -- no `title`, `comparable`, \
             `contextKey`, or `modifierKey`, none of which is a well-defined fact about a hook \
             body on its own (see `HookFingerprint`'s doc comment for why each is omitted \
             rather than published with an always-the-same value): {hook}"
    );
}

/// Hook locations must be relativized against the analysis root exactly as test locations
/// are.
///
/// Both surfaces that publish a hook `Location` are asserted in one run, because they share
/// one root cause and a fix applied to only one of them would leave the other reporting
/// checkout-specific absolute paths: the `"hook"` records of `--emit-test-fingerprints`
/// (consumed by the isolation gate, and compared across machines) and the `locations` of a
/// `redundant-hook` finding (which every reporter prints, and which `Finding::fingerprint`
/// hashes into a baseline entry).
///
/// The file is written one directory *below* the root so a correct result still carries a
/// directory component: asserting only on the basename would pass against an implementation
/// that truncated the path instead of stripping the root prefix.
#[test]
fn hook_locations_are_relativized_against_the_analysis_root_like_test_locations() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::create_dir_all(root.join("suites")).unwrap();
    std::fs::write(
        root.join("suites/hooks.test.ts"),
        TWO_REDUNDANT_BEFORE_EACH_HOOKS,
    )
    .unwrap();

    let lines = run_jsonl(root, &["--reporters", "jsonl", "--emit-test-fingerprints"]);

    let hooks = records_of(&lines, "hook");
    assert_eq!(hooks.len(), 2, "one record per beforeEach: {lines:#?}");
    for hook in &hooks {
        assert_eq!(
            hook["path"], "suites/hooks.test.ts",
            "a hook record's path must be relative to the analysis root, exactly as a test \
                 record's is -- an absolute path here differs on every machine and checkout, \
                 which makes this stream's `\"hook\"` records undiffable for the isolation gate \
                 that consumes them: {hook}"
        );
    }

    assert_redundant_hook_locations(&lines);

    // The test records in the same run are the control: whatever form they take, the hook
    // records above must take the identical one.
    for test in records_of(&lines, "test") {
        assert_eq!(
            test["path"], "suites/hooks.test.ts",
            "sanity: test locations were already relativized, and are what the hook \
                 locations above are being held to: {test}"
        );
    }
}
