//! Existing baselines contracts, sharing the same fixture owners.
use super::*;

/// Build overlapping counted cases independently of the final display limit.
fn weighted_finish_input(path: &str) -> (Vec<Finding>, Baseline) {
    let excluded_pair = |path: &str, title: &str, line| {
        let mut finding = pair(path, title, line);
        finding.cases.push((location(path, line), None, None, 1));
        finding
    };
    let accepted = excluded_pair(path, "repeated", 20);
    let baseline = baseline_from_findings(std::slice::from_ref(&accepted));
    let mut repeated = pair(path, "repeated", 40);
    let case = |row, call| {
        (
            location(path, 40),
            Some(row),
            Some(("caller.test.ts".into(), vec![call])),
            2,
        )
    };
    repeated.cases = vec![case(0, 1), case(1, 1)];
    let mut suite = pair(path, "suite", 70);
    suite.rule = Rule::DuplicateSuite;
    suite.severity = Severity::Warning;
    suite.covers = Some(crate::model::Covers {
        severity: Severity::Error,
        locations: vec![location(path, 40)],
        cases: vec![case(0, 1), case(0, 2)],
    });
    let findings = vec![
        excluded_pair(path, "repeated", 2),
        accepted,
        repeated,
        suite,
        excluded_pair("untouched.test.ts", "elsewhere", 1),
    ];
    (findings, baseline)
}

/// Gate cases shared by direct and covered findings count once after suppression and baselining.
#[test]
fn finishing_counts_distinct_weighted_cases_before_the_display_cap() {
    let path = "cart.test.ts";
    let (findings, baseline) = weighted_finish_input(path);
    let suppressions = scan_inline_suppressions(
        "// vitest-dedup-disable-next-line recorded\ntest()",
        path.into(),
    );
    let finished = crate::analysis::finish_with_display_limit(
        findings,
        Default::default(),
        Some(&BTreeSet::from([PathBuf::from(path)])),
        Some(&baseline),
        &InlineSuppressionIndex::new(&suppressions),
        1,
    );
    assert_eq!(finished.modes.suppressions_applied, 1);
    assert_eq!(finished.modes.withheld_unchanged, 1);
    assert_eq!(
        (finished.modes.baselined, finished.modes.new_findings),
        (1, 2)
    );
    assert_eq!(finished.error_cases, 6);
    assert!(finished.had_error_finding);
    assert_eq!(finished.findings.len(), 1);
    assert_eq!(finished.causes.findings_truncated, 2);
    assert!(finished.findings[0].baselined);
    assert_eq!(finished.findings[0].locations[0].span.start.line, 20);
}

/// A formerly colliding title has its own allowance; old versions cannot lend it acceptance.
#[test]
fn nc65_baselines_distinguish_code_units_and_reject_lossy_versions() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("baseline.json");
    let surrogate = pair("a.test.ts", &crate::lang::text::from_utf16([0xd800]), 1);
    let literal = pair("a.test.ts", &crate::lang::text::from_utf8("�d800"), 1);
    assert_ne!(surrogate.fingerprint(), literal.fingerprint());
    write_baseline(&path, std::slice::from_ref(&surrogate)).unwrap();
    let baseline = load_baseline(&path).unwrap();
    let mut findings = vec![surrogate, literal];
    assert_eq!(apply_baseline(&mut findings, &baseline), (1, 1));
    assert!(findings[0].baselined);
    assert!(!findings[1].baselined);
    let json = std::fs::read_to_string(&path).unwrap();
    assert!(json.contains(r#"\\ud800"#));
    std::fs::write(
        &path,
        json.replace("vitestDedupFingerprint/v3", "vitestDedupFingerprint/v2"),
    )
    .unwrap();
    assert!(load_baseline(&path)
        .unwrap_err()
        .to_string()
        .contains("fingerprint version"));
}

/// Regression fixture for baseline/change filtering: a written baseline reads back and
/// matches the findings it recorded.
#[test]
fn a_written_baseline_reads_back_and_matches_the_findings_it_recorded() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("nested/vitest-dedup-baseline.json");
    let mut findings = vec![
        pair("src/a.test.ts", "suite > a", 10),
        pair("src/b.test.ts", "suite > b", 10),
    ];

    let update = write_baseline(&path, &findings).unwrap();
    assert_eq!(update.recorded, 2);
    assert_eq!(update.added, 2);
    assert_eq!(update.removed, 0);

    let baseline = load_baseline(&path).unwrap();
    assert_eq!(baseline.total(), 2);
    let (baselined, new) = apply_baseline(&mut findings, &baseline);
    assert_eq!((baselined, new), (2, 0));
    assert_eq!(findings.len(), 2);
    assert!(findings.iter().all(|finding| finding.baselined));
}

/// Regression fixture for baseline/change filtering: the written file is sorted
/// deterministic and newline terminated.
#[test]
fn the_written_file_is_sorted_deterministic_and_newline_terminated() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("baseline.json");
    let findings = vec![
        pair("src/z.test.ts", "suite > z", 10),
        pair("src/a.test.ts", "suite > a", 10),
    ];
    write_baseline(&path, &findings).unwrap();
    let first = std::fs::read_to_string(&path).unwrap();

    // Same findings, opposite order in: the file must be byte-identical, or a baseline would
    // churn in review every time analysis reordered anything.
    let reversed: Vec<Finding> = findings.iter().rev().cloned().collect();
    write_baseline(&path, &reversed).unwrap();
    assert_eq!(first, std::fs::read_to_string(&path).unwrap());
    assert!(first.ends_with("}\n"));

    let parsed: BaselineFile = serde_json::from_str(&first).unwrap();
    let fingerprints: Vec<&String> = parsed
        .findings
        .iter()
        .map(|entry| &entry.fingerprint)
        .collect();
    let mut sorted = fingerprints.clone();
    sorted.sort();
    assert_eq!(fingerprints, sorted, "entries must be fingerprint-sorted");
    assert_eq!(parsed.fingerprint_version, FINGERPRINT_VERSION);
    assert_eq!(parsed.schema_version, BASELINE_SCHEMA_VERSION);
}

/// Regression fixture for baseline/change filtering: a baseline survives a finding moving
/// within its file.
#[test]
fn a_baseline_survives_a_finding_moving_within_its_file() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("baseline.json");
    write_baseline(&path, &[pair("src/a.test.ts", "suite > a", 10)]).unwrap();

    // Same finding, 200 lines further down: the fingerprint is location-independent, so the
    // baseline must still match it.
    let mut moved = vec![pair("src/a.test.ts", "suite > a", 210)];
    let baseline = load_baseline(&path).unwrap();
    assert_eq!(apply_baseline(&mut moved, &baseline), (1, 0));
}

// -- the collision case ----------------------------------------------------------------

#[test]
fn one_fingerprint_can_legitimately_cover_several_findings_and_is_counted_not_deduplicated() {
    // `Finding::fingerprint`'s documented collision: a run of more than two tests sharing one
    // copy-pasted title is emitted as a spanning set of pairwise findings, and two of those
    // pairs carry the identical (path, title) participant set. A baseline keyed on
    // fingerprint *uniqueness* accepts one and reports the other as new forever.
    let path = "src/copy-paste.test.ts";
    let title = "suite > renders correctly";
    let first = finding(Rule::DuplicateTest, &[(path, 10, title), (path, 20, title)]);
    let second = finding(Rule::DuplicateTest, &[(path, 30, title), (path, 40, title)]);
    assert_eq!(
        first.fingerprint(),
        second.fingerprint(),
        "sanity: this test is meaningless unless these genuinely collide"
    );
    assert_ne!(first.locations, second.locations);

    let directory = tempfile::tempdir().unwrap();
    let baseline_path = directory.path().join("baseline.json");
    let mut findings = vec![first, second];
    let update = write_baseline(&baseline_path, &findings).unwrap();
    assert_eq!(update.recorded, 2, "both occurrences must be recorded");

    let file: BaselineFile =
        serde_json::from_str(&std::fs::read_to_string(&baseline_path).unwrap()).unwrap();
    assert_eq!(file.findings.len(), 1, "one fingerprint");
    assert_eq!(file.findings[0].count, 2, "two occurrences of it");

    let baseline = load_baseline(&baseline_path).unwrap();
    assert_eq!(
        apply_baseline(&mut findings, &baseline),
        (2, 0),
        "both colliding findings must be accepted, not just the first"
    );
}

#[test]
fn adding_a_third_occurrence_of_an_accepted_fingerprint_is_still_new() {
    // The other half of counting: an allowance of 2 must not silently accept a 3rd copy.
    let path = "src/copy-paste.test.ts";
    let title = "suite > renders correctly";
    let make = |a: u32, b: u32| finding(Rule::DuplicateTest, &[(path, a, title), (path, b, title)]);

    let directory = tempfile::tempdir().unwrap();
    let baseline_path = directory.path().join("baseline.json");
    write_baseline(&baseline_path, &[make(10, 20), make(30, 40)]).unwrap();

    let baseline = load_baseline(&baseline_path).unwrap();
    let mut grown = vec![make(10, 20), make(30, 40), make(50, 60)];
    assert_eq!(apply_baseline(&mut grown, &baseline), (2, 1));
    assert!(!grown[2].baselined, "the third copy is new debt");
}

// -- rejecting a baseline that cannot be trusted -----------------------------------------

#[test]
fn a_stale_or_malformed_baseline_is_an_error_never_a_silent_empty_baseline() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("baseline.json");

    let cases: [(&str, &str); 5] = [
        ("not json at all", "failed to parse baseline"),
        (
            r#"{"schemaVersion":99,"fingerprintVersion":"vitestDedupFingerprint/v3","findings":[]}"#,
            "schema version",
        ),
        (
            r#"{"schemaVersion":1,"fingerprintVersion":"vitestDedupFingerprint/v0","findings":[]}"#,
            "fingerprint version",
        ),
        (
            r#"{"schemaVersion":1,"fingerprintVersion":"vitestDedupFingerprint/v3","findings":[{"fingerprint":"vitestDedupFingerprint/v3:aaaa","count":0}]}"#,
            "0 occurrences",
        ),
        (
            r#"{"schemaVersion":1,"fingerprintVersion":"vitestDedupFingerprint/v3","findings":[{"fingerprint":"vitestDedupFingerprint/v3:aaaa","count":1},{"fingerprint":"vitestDedupFingerprint/v3:aaaa","count":1}]}"#,
            "same fingerprint twice",
        ),
    ];
    for (content, expected) in cases {
        std::fs::write(&path, content).unwrap();
        let error = load_baseline(&path).unwrap_err();
        let text = format!("{error:#}");
        assert!(
            text.contains(expected),
            "expected {expected:?} in {text:?} for {content}"
        );
    }
}
