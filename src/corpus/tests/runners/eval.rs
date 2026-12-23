//! Direct eval guards and retained imported-runner controls.

use super::*;

/// Dynamic registration remains visibly partial even when there is no static test node to count.
#[test]
fn direct_eval_without_a_static_test_site_is_not_a_complete_empty_read() {
    let source =
        include_str!("../../../../fixtures/recall/runner-eval-binding-guard/eval-only.test.ts");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("eval-only.test.ts");
    std::fs::write(&path, source).unwrap();
    let mut engine = Engine::default();
    let read = engine.read_with_sources(
        &path,
        std::path::Path::new("eval-only.test.ts"),
        source,
        Setting::vitest5(dir.path()),
        false,
        Vec::new(),
    );
    assert_eq!(engine.tests, 0);
    assert!(read.partial);
    let excluded = read.excluded_file.unwrap();
    assert_eq!(
        excluded.reason,
        crate::model::ExclusionReason::UnresolvedContext
    );
    assert!(excluded.detail.contains("eval"));
}

/// Direct eval invalidates captured-input substitution; an ordinary member named eval does not.
#[test]
fn owned_eval_binding_guard_retains_the_safe_imported_runner() {
    let unsafe_helper =
        include_str!("../../../../fixtures/recall/runner-eval-binding-guard/unsafe.ts");
    let safe_helper = include_str!("../../../../fixtures/recall/runner-eval-binding-guard/safe.ts");
    let unsafe_caller =
        include_str!("../../../../fixtures/recall/runner-eval-binding-guard/unsafe.test.ts");
    let safe_caller =
        include_str!("../../../../fixtures/recall/runner-eval-binding-guard/safe.test.ts");
    let mut results = corpora(
        &[
            ("unsafe.ts", unsafe_helper),
            ("safe.ts", safe_helper),
            ("unsafe.test.ts", unsafe_caller),
            ("safe.test.ts", safe_caller),
        ],
        &["unsafe.test.ts", "safe.test.ts"],
    );
    let safe = results.pop().unwrap();
    let refused = results.pop().unwrap();
    assert_eq!(refused.tests.len(), 1);
    assert!(refused.tests.iter().all(|case| case.exclusion.is_some()));
    assert!(refused.helper_sources.is_empty());
    assert!(findings_in(refused, "unsafe.test.ts").is_empty());
    assert_eq!(safe.tests.len(), 2);
    assert!(safe.tests.iter().all(|case| case.exclusion.is_none()));
    let duplicates: Vec<_> = findings_in(safe, "safe.test.ts")
        .into_iter()
        .filter(|finding| finding.rule == Rule::DuplicateTest)
        .collect();
    assert_eq!(duplicates.len(), 1, "{duplicates:?}");
    assert_eq!(duplicates[0].titles, ["safe first", "safe second"]);
}

/// Table callbacks keep unbound inputs when direct eval defeats the readonly binding proof.
#[test]
fn owned_eval_row_guard_retains_unbound_dimensions_and_safe_row_substitution() {
    let unsafe_rows =
        include_str!("../../../../fixtures/recall/runner-eval-binding-guard/rows-unsafe.test.ts");
    let safe_rows =
        include_str!("../../../../fixtures/recall/runner-eval-binding-guard/rows-safe.test.ts");
    let mut results = corpora(
        &[
            ("rows-unsafe.test.ts", unsafe_rows),
            ("rows-safe.test.ts", safe_rows),
        ],
        &["rows-unsafe.test.ts", "rows-safe.test.ts"],
    );
    let safe = results.pop().unwrap();
    let unsafe_rows = results.pop().unwrap();
    assert_eq!(unsafe_rows.tests.len(), 4);
    let excluded = unsafe_rows
        .tests
        .iter()
        .filter(|case| case.exclusion.is_some())
        .count();
    assert_eq!(
        findings_in(unsafe_rows, "rows-unsafe.test.ts")
            .iter()
            .filter(|finding| finding.rule == Rule::DuplicateTest)
            .count(),
        0
    );
    assert_eq!(excluded, 4);
    assert_eq!(safe.tests.len(), 2);
    assert!(safe.tests.iter().all(|case| case.exclusion.is_none()));
    let duplicates: Vec<_> = findings_in(safe, "rows-safe.test.ts")
        .into_iter()
        .filter(|finding| finding.rule == Rule::DuplicateTest)
        .collect();
    assert_eq!(duplicates.len(), 1, "{duplicates:?}");
    assert_eq!(duplicates[0].titles, ["safe row first", "safe row second"]);
}
