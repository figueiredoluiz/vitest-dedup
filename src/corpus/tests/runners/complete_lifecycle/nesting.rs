//! An effect's relative owner nesting is part of its lifecycle identity.

use super::*;

/// Equal source-order writes in different parent/child orders must not join helper tests.
#[test]
fn nested_hook_owners_preserve_every_context() {
    let source = include_str!(
        "../../../../../fixtures/oracle/caller-lifecycle-complete/nested-hook-order.test.ts"
    );
    let corpus = diagnostic(source, ("runner.ts", RUNNER));
    assert_eq!(corpus.tests.len(), 8);
    assert!(corpus.exclusions().is_empty(), "{:?}", corpus.exclusions());
    let helpers: Vec<_> = corpus
        .tests
        .iter()
        .filter(|test| test.origin.is_some())
        .collect();
    assert_eq!(helpers.len(), 4);
    assert_eq!(contexts::keys(helpers[0]), contexts::keys(helpers[1]));
    assert_eq!(contexts::keys(helpers[2]), contexts::keys(helpers[3]));
    for (left, right) in contexts::keys(helpers[0])
        .into_iter()
        .zip(contexts::keys(helpers[2]))
    {
        assert_ne!(left, right);
    }
    assert_eq!(duplicate_count("case.test.ts", corpus), 2);
}

/// Extra empty owner levels preserve each positive equivalence class in every key family.
#[test]
fn empty_owner_ancestors_preserve_positive_keys() {
    let nested = include_str!(
        "../../../../../fixtures/oracle/caller-lifecycle-complete/empty-owner.test.ts"
    );
    let mut source = nested.to_owned();
    for depth in 0..=6 {
        equal_owner_keys(&source);
        let opening = "  describe('nested', () => {";
        let closing = "\n  })\n})";
        assert_eq!(source.matches(opening).count(), 1);
        assert_eq!(source.matches(closing).count(), 1);
        source = source.replace(
            opening,
            &format!("  describe('empty {depth}', () => {{\n{opening}"),
        );
        source = source.replace(closing, &format!("\n  }}){closing}"));
    }
}

/// Equal graphs share a source snapshot; absolute qualifiers are never compared across roots.
fn equal_owner_keys(source: &str) {
    let corpus = diagnostic(source, ("runner.ts", RUNNER));
    assert_eq!(corpus.tests.len(), 6);
    assert!(corpus.exclusions().is_empty(), "{:?}", corpus.exclusions());
    let helpers: Vec<_> = corpus
        .tests
        .iter()
        .filter(|test| test.origin.is_some())
        .collect();
    let callers: Vec<_> = corpus
        .tests
        .iter()
        .filter(|test| test.origin.is_none())
        .collect();
    assert_eq!((helpers.len(), callers.len()), (4, 2));
    for helper in &helpers[1..] {
        assert_eq!(contexts::keys(helpers[0]), contexts::keys(helper));
    }
    assert_eq!(contexts::keys(callers[0]), contexts::keys(callers[1]));
    assert_eq!(duplicate_count("case.test.ts", corpus), 4);
}
