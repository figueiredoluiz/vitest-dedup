//! Census of completed CLI outcomes, independent of source spelling.
use super::*;
use std::cell::RefCell;
use std::collections::BTreeSet;

thread_local! {
    static OBSERVED: RefCell<Option<BTreeSet<String>>> = const { RefCell::new(None) };
}

/// Record actual emitted primary and secondary reasons only while this thread runs the census.
pub(super) fn observe(report: &Value) {
    OBSERVED.with_borrow_mut(|observed| {
        let Some(codes) = observed.as_mut() else {
            return;
        };
        for entry in report["excludedFiles"].as_array().unwrap() {
            codes.insert(entry["reason"].as_str().unwrap().to_owned());
            for reason in entry["otherReasons"].as_array().unwrap() {
                codes.insert(reason.as_str().unwrap().to_owned());
            }
        }
    });
}

/// Clear collection even when one of the called scenario assertions panics.
struct Reset;
impl Drop for Reset {
    fn drop(&mut self) {
        OBSERVED.with_borrow_mut(|observed| *observed = None);
    }
}

/// This census covers CLI-reachable reasons; Engine record tests own the two internal failures.
#[test]
fn every_cli_reason_is_observed_in_a_completed_scenario() {
    OBSERVED.with_borrow_mut(|observed| *observed = Some(BTreeSet::new()));
    let _reset = Reset;
    let cases: &[fn()] = &[
        super::limits::source_nesting_refusal_retains_the_exact_accepted_neighbour,
        super::cases1::file_level_refusals_are_listed_with_their_own_code,
        super::cases1::independent_context_reasons_are_both_listed,
        super::cases1::a_file_skipped_because_project_config_is_unreadable_is_listed,
        super::cases2::an_import_leaving_the_root_leads_the_helper_refusal_it_causes,
        super::cases2::an_undetermined_globals_setting_is_globals_undetermined,
        super::cases2::a_file_that_is_not_utf8_is_unreadable,
        super::cases2::the_analyzer_stops_at_the_memory_budget,
        super::cases2::refused_package_metadata_is_reported_without_tainting_independent_files,
        super::cases3::the_analyzer_lists_why_each_test_is_not_compared,
        super::cases4::the_analyzer_excludes_non_hoisted_mock_files_and_fails_incomplete_gates,
        super::cases4::the_analyzer_counts_benchmarks_as_not_compared,
    ];
    for case in cases {
        case();
    }
    let observed = OBSERVED.with_borrow_mut(|observed| observed.take().unwrap());
    // Unsupported extensions are not discovered by the CLI. A recovered worker panic is
    // injected only by corpus::tests::engine_records, whose assertions inspect real entries.
    let internal = BTreeSet::from(["unsupported-source", "extraction-failed"]);
    let expected: BTreeSet<_> = ExclusionReason::ALL
        .iter()
        .map(|reason| reason.code())
        .filter(|code| !internal.contains(code))
        .map(str::to_owned)
        .collect();
    assert_eq!(observed, expected);
}
