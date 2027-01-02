//! Baseline validation boundaries share the same owned finding builders.
use super::*;

/// The two bounds on an untrusted baseline file, each checked at the size that crosses it
/// rather than comfortably past it. Both must be operational errors: a baseline whose input
/// is unknown cannot be allowed to resolve to "suppress nothing" (a wall of apparently-new
/// findings) or "suppress everything" (a silent pass).
///
/// The entry-count file is kept under the byte limit on purpose, so it is the entry limit and
/// not the byte limit that rejects it -- the two guards are otherwise indistinguishable from
/// the outside, and removing the entry limit would leave this file parsing happily.
#[test]
fn an_oversized_or_overlong_baseline_is_rejected_by_the_bound_it_actually_crosses() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("baseline.json");

    let mut oversized = String::from("[");
    oversized.push_str(&" ".repeat(usize::try_from(MAX_BASELINE_BYTES).unwrap()));
    assert!(oversized.len() as u64 > MAX_BASELINE_BYTES);
    std::fs::write(&path, &oversized).unwrap();
    let error = format!("{:#}", load_baseline(&path).unwrap_err());
    assert!(
        error.contains(&format!("exceeds the {MAX_BASELINE_BYTES} byte limit")),
        "{error}"
    );

    let mut overlong = String::from(
        r#"{"schemaVersion":1,"fingerprintVersion":"vitestDedupFingerprint/v3","findings":["#,
    );
    for index in 0..=MAX_BASELINE_ENTRIES {
        if index > 0 {
            overlong.push(',');
        }
        overlong.push_str(r#"{"fingerprint":"","count":1}"#);
    }
    overlong.push_str("]}");
    assert!(
        (overlong.len() as u64) < MAX_BASELINE_BYTES,
        "the entry-limit fixture must stay under the byte limit, or it proves the wrong guard"
    );
    std::fs::write(&path, &overlong).unwrap();
    let error = format!("{:#}", load_baseline(&path).unwrap_err());
    assert!(
        error.contains(&format!("past the {MAX_BASELINE_ENTRIES} entry limit")),
        "{error}"
    );
}

/// A file-level `fingerprintVersion` that matches says nothing about the entries under it: a
/// three-way merge can leave a `v0` entry inside a `v1` file. Such an entry can never match a
/// finding this build emits, so it would silently accept nothing while looking like accepted
/// debt -- an allowance that quietly does nothing is worse than an error.
#[test]
fn a_baseline_entry_whose_fingerprint_is_not_a_versioned_value_is_rejected() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("baseline.json");
    std::fs::write(
        &path,
        r#"{"schemaVersion":1,"fingerprintVersion":"vitestDedupFingerprint/v3","findings":[{"fingerprint":"cukeDedupFingerprint/v2:aaaa","count":1}]}"#,
    )
    .unwrap();
    let error = format!("{:#}", load_baseline(&path).unwrap_err());
    assert!(
        error.contains(&format!("not a `{FINGERPRINT_VERSION}` value")),
        "{error}"
    );
}

/// `is_empty` is the question "does this baseline accept anything at all", and a baseline is
/// measured by the total instances it accepts, not by how many distinct fingerprints it
/// lists. A `count`-blind implementation would call a file holding one fingerprint with
/// `count: 3` a baseline of one.
#[test]
fn a_baseline_is_empty_only_when_it_accepts_no_instance_at_all() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("baseline.json");

    std::fs::write(
        &path,
        r#"{"schemaVersion":1,"fingerprintVersion":"vitestDedupFingerprint/v3","findings":[]}"#,
    )
    .unwrap();
    let empty = load_baseline(&path).unwrap();
    assert!(empty.is_empty());
    assert_eq!(empty.total(), 0);
    assert!(Baseline::default().is_empty());

    write_baseline(&path, &[pair("src/a.test.ts", "suite > a", 10)]).unwrap();
    let recorded = load_baseline(&path).unwrap();
    assert!(!recorded.is_empty());
    assert_eq!(recorded.total(), 1);

    // One fingerprint, three accepted instances: the total counts instances, not keys.
    let text = std::fs::read_to_string(&path)
        .unwrap()
        .replace(r#""count": 1"#, r#""count": 3"#);
    std::fs::write(&path, text).unwrap();
    let multiple = load_baseline(&path).unwrap();
    assert!(!multiple.is_empty());
    assert_eq!(multiple.total(), 3);
}

#[test]
fn annotation_fields_are_sanitized_and_bounded_on_the_way_into_the_file() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("baseline.json");
    let hostile = format!("a\u{202e}b\nc{}", "x".repeat(500));
    write_baseline(&path, &[pair("src/a.test.ts", &hostile, 10)]).unwrap();

    let raw = std::fs::read_to_string(&path).unwrap();
    assert!(!raw.contains('\u{202e}'), "bidi override reached the file");
    let file: BaselineFile = serde_json::from_str(&raw).unwrap();
    for title in &file.findings[0].tests {
        assert!(!title.contains('\n'));
        assert!(title.chars().count() <= MAX_BASELINE_TITLE_CHARS);
    }
    assert_eq!(file.findings[0].rule, "duplicate-test");
}

#[test]
fn rewriting_reports_what_it_added_and_removed() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("baseline.json");
    write_baseline(
        &path,
        &[
            pair("src/a.test.ts", "suite > a", 10),
            pair("src/b.test.ts", "suite > b", 10),
        ],
    )
    .unwrap();

    // `b` was fixed, `c` appeared.
    let update = write_baseline(
        &path,
        &[
            pair("src/a.test.ts", "suite > a", 10),
            pair("src/c.test.ts", "suite > c", 10),
        ],
    )
    .unwrap();
    assert_eq!(update.recorded, 2);
    assert_eq!(update.added, 1);
    assert_eq!(update.removed, 1);
}

// -- changed-file filtering ---------------------------------------------------------------

#[test]
fn a_finding_is_kept_when_any_participant_is_in_a_changed_file() {
    let mut findings = vec![
        // Cross-file: only the *second* participant was touched. Keying on the primary
        // location alone would drop this, which is the half of cross-file-duplicate a
        // changed-files run most needs to see.
        finding(
            Rule::CrossFileDuplicate,
            &[
                ("src/untouched.test.ts", 10, "a"),
                ("src/touched.test.ts", 10, "b"),
            ],
        ),
        pair("src/elsewhere.test.ts", "suite > x", 10),
    ];
    let changed = BTreeSet::from([PathBuf::from("src/touched.test.ts")]);
    let withheld = retain_changed_findings(&mut findings, &changed);
    assert_eq!(withheld, 1);
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].rule, Rule::CrossFileDuplicate);
}

#[test]
fn severity_and_inert_flags_do_not_affect_baseline_identity() {
    // A config-only change (lowering a rule's severity) must not re-earn every baseline entry.
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("baseline.json");
    write_baseline(&path, &[pair("src/a.test.ts", "suite > a", 10)]).unwrap();

    let mut lowered = vec![pair("src/a.test.ts", "suite > a", 10)];
    lowered[0].severity = Severity::Warning;
    lowered[0].inert = vec![true, false];
    let baseline = load_baseline(&path).unwrap();
    assert_eq!(apply_baseline(&mut lowered, &baseline), (1, 0));
}

// -- git -----------------------------------------------------------------------------------
