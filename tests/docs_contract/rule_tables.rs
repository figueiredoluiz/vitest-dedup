//! Existing rule tables contracts, sharing the original fixtures.
use super::*;

/// The reason codes documented in docs/incomplete-runs.md are exactly the codes the binary emits,
/// in the order the code lists them (the order `otherReasons` is sorted in).
#[test]
fn documented_exclusion_reason_codes_are_exactly_the_emitted_set() {
    let documented: Vec<String> = parse_table(
        INCOMPLETE_RUNS_DOC,
        &["Code", "Meaning"],
        "docs/incomplete-runs.md",
    )
    .into_iter()
    .map(|row| row[0].clone())
    .collect();
    let emitted: Vec<String> = vitest_dedup::model::ExclusionReason::ALL
        .iter()
        .map(|reason| reason.code().to_owned())
        .collect();
    assert_eq!(documented, emitted);
}

/// Every rule id documented in docs/rules.md parses in the config API and the `--rule` flag.
#[test]
fn every_documented_rule_id_is_accepted_by_the_rule_flag() {
    for (id, _default, _meaning) in rule_table() {
        config::parse_rule_id(&id).unwrap_or_else(|error| {
            panic!("docs/rules.md documents rule `{id}`, but config::parse_rule_id rejected it: {error}")
        });
        ParsedArgs::parse_from(["vitest-dedup", "--rule", &format!("{id}=warning")])
            .unwrap_or_else(|error| {
                panic!(
                    "docs/rules.md documents rule `{id}`, but `--rule {id}=warning` was rejected: \
                     {error}"
                )
            });
    }
}

/// The `--rule` flag rejects an id that no rule table documents.
#[test]
fn rule_flag_rejects_an_id_no_table_documents() {
    assert!(
        ParsedArgs::parse_from(["vitest-dedup", "--rule", "not-a-real-rule=warning"]).is_err(),
        "`--rule` must reject an unknown rule id rather than silently accepting it"
    );
}

/// The docs/rules.md table lists exactly the rules in `Rule::ALL`: none missing, none extra.
#[test]
fn documented_rule_table_enumerates_every_rule_the_binary_implements() {
    let documented: BTreeSet<String> = rule_table().into_iter().map(|(id, _, _)| id).collect();
    let implemented: BTreeSet<String> = Rule::ALL.iter().map(|rule| rule.id().to_owned()).collect();
    assert_eq!(
        documented, implemented,
        "docs/rules.md's rule table (left) and Rule::ALL in src/model.rs (right) disagree about which \
         rules exist; see the two sets above for exactly which id(s) are undocumented or stale"
    );
}

#[test]
/// Each documented default severity must match the rule's real default; see docs/rules.md.
fn documented_default_severities_are_observed_in_a_real_report() {
    for (id, default_severity, _meaning) in rule_table() {
        let expected = default_severity.to_lowercase();
        config::parse_severity(&expected).unwrap_or_else(|error| {
            panic!(
                "docs/rules.md gives rule `{id}` an invalid severity `{default_severity}`: {error}"
            )
        });
        let directory = tempfile::tempdir().unwrap();
        write_rule_fixture(&id, directory.path());
        assert_default_rule_severity(&id, &expected, directory.path());
    }
}

/// Produce an owned triggering input for every documented rule, including default-off rules.
fn write_rule_fixture(id: &str, root: &Path) {
    match id {
        "duplicate-test" => write_duplicate_fixture(root),
        "duplicate-test-name" => write_name_collision_fixture(root),
        "parameterization-candidate" => write_parameterization_fixture(root),
        "near-duplicate-test" => write_near_duplicate_fixture(root),
        "cross-file-duplicate" => write_cross_file_duplicate_fixture(root),
        "subsumed-test" => write_subsumed_fixture(root),
        "duplicate-suite" => write_duplicate_suite_fixture(root),
        "duplicate-each-row" => write_duplicate_each_row_fixture(root),
        "redundant-hook" => write_redundant_hook_fixture(root),
        other => panic!("docs/rules.md documents `{other}` without a triggering fixture"),
    }
}

/// Validate the documented severity against completed analysis and a positive retention control.
fn assert_default_rule_severity(id: &str, expected: &str, root: &Path) {
    let result = report::report_on(root, &[]);
    assert!(
        result["testsAnalyzed"].as_u64().unwrap() > 0,
        "{id}: {result}"
    );
    let matching: Vec<_> = report::findings(&result)
        .iter()
        .filter(|finding| finding["rule"] == id)
        .collect();
    if expected == "off" {
        assert!(matching.is_empty(), "default-off {id}: {result}");
        let enabled = report::report_on(root, &["--rule", &format!("{id}=warning")]);
        assert!(enabled["testsAnalyzed"].as_u64().unwrap() > 0);
        assert!(
            report::findings(&enabled)
                .iter()
                .any(|finding| finding["rule"] == id),
            "{id}: {enabled}"
        );
    } else {
        assert!(!matching.is_empty(), "{id}: {result}");
        for finding in matching {
            assert_eq!(finding["severity"], expected, "{id}: {result}");
        }
    }
}
