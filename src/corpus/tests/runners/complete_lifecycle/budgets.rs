//! Warm intrinsic facts and caller owner work retain the existing batch bounds.

use super::*;

/// Repeated calls share one mock fact read while retaining every invocation's participants.
#[test]
fn repeated_calls_keep_mock_boundaries_and_positive_pairs() {
    let original = include_str!(
        "../../../../../fixtures/oracle/caller-lifecycle-complete/mock-before.test.ts"
    );
    assert_eq!(original.matches("install()").count(), 1);
    for count in [1, 8, 32] {
        let source = original.replace("install()", &"install();\n".repeat(count));
        crate::inventory::lifecycle::take_work();
        let corpus = caller(&source);
        let (reads, nodes) = crate::inventory::lifecycle::take_work();
        assert_eq!(reads, 1, "warm calls must not reread the caller: {count}");
        assert!(
            nodes > 0 && nodes < source.len(),
            "linear caller boundary pass: {nodes}"
        );
        assert_eq!(corpus.tests.len(), count * 2 + 2);
        assert!(corpus.exclusions().is_empty(), "{:?}", corpus.exclusions());
        let plain = format!(
            "import {{ install }} from './runner';\n{}",
            "install();\n".repeat(count)
        );
        let plain = caller(&plain);
        assert_eq!(plain.tests.len(), count * 2);
        assert!(plain.exclusions().is_empty());
        assert_eq!(
            duplicate_count("case.test.ts", corpus),
            duplicate_count("case.test.ts", plain) + 1
        );
    }
}

/// Deferred lexical depth and width each cost one boundary visit per owned node.
#[test]
fn mock_boundary_work_stays_linear_with_lexical_nesting() {
    let source = include_str!(
        "../../../../../fixtures/oracle/caller-lifecycle-complete/mock-before.test.ts"
    );
    for depth in [1, 16, 64] {
        let mut extra = String::new();
        for index in 0..depth {
            extra.push_str(&format!("function unused{index}() {{"));
        }
        extra.push_str(&"}".repeat(depth));
        let source = format!("{source}\n{extra}");
        crate::inventory::lifecycle::take_work();
        let corpus = caller(&source);
        let (reads, nodes) = crate::inventory::lifecycle::take_work();
        assert_eq!(corpus.tests.len(), 4);
        assert!(corpus.exclusions().is_empty());
        assert_eq!(reads, 1);
        assert!(nodes > depth && nodes < source.len());
        assert_eq!(duplicate_count("case.test.ts", corpus), 2);
    }
}

/// Large local facts cannot consume the allowance and then publish a partial helper expansion.
#[test]
fn mock_lifecycle_work_refuses_atomically_at_the_existing_limit() {
    let original = include_str!(
        "../../../../../fixtures/oracle/caller-lifecycle-complete/mock-before.test.ts"
    );
    let source = format!("{original}\n/*{}*/", "x".repeat(2 * 1024 * 1024));
    let corpus = caller(&source);
    assert_eq!(corpus.tests.len(), 3);
    assert!(corpus
        .tests
        .iter()
        .any(|case| case.exclusion == Some(Exclusion::RegisteredElsewhere)));
    assert!(!corpus.exclusions().is_empty());
}
