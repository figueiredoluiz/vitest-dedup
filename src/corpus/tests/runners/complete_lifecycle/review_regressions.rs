//! Whole-result controls for shared owners, source identity and implicit cleanup.

use super::*;
use crate::framework::{HookTiming, Registers};
use crate::inventory::SiteKind;

/// Fresh local allocations preserve helper participants both with and without caller hooks.
#[test]
fn fresh_test_local_mocks_preserve_helper_comparison() {
    for source in [
        include_str!(
            "../../../../../fixtures/oracle/caller-lifecycle-complete/test-local-mock.test.ts"
        ),
        include_str!(
            "../../../../../fixtures/oracle/caller-lifecycle-complete/test-local-mock-hook.test.ts"
        ),
    ] {
        let corpus = caller(source);
        assert_eq!(corpus.tests.len(), 4, "{source}");
        assert!(
            corpus.exclusions().is_empty(),
            "{source}: {:?}",
            corpus.exclusions()
        );
        assert_eq!(
            corpus
                .tests
                .iter()
                .filter(|test| test.origin.is_some())
                .count(),
            2,
            "{source}"
        );
        assert_eq!(duplicate_count("case.test.ts", corpus), 1, "{source}");
    }
}

/// The shared scheduling cache must retain each projected owner before any outer guard runs.
#[test]
fn shared_hook_scheduling_keeps_all_effective_owners() {
    let source = include_str!(
        "../../../../../fixtures/oracle/caller-lifecycle-complete/shared-deferred-hooks.test.ts"
    );
    crate::testing::project(source, &[], false, |root, parsed, found, _| {
        let mut structure = crate::normal::Structure::of(parsed, found);
        let mut suites: Vec<_> = structure.suites.keys().copied().collect();
        suites.sort_by_key(|&node| parsed.tree.span(node).start);
        assert_eq!(suites.len(), 3);
        let shared: Vec<_> = found
            .sites
            .iter()
            .filter(|site| {
                site.kind == SiteKind::Registers(Registers::Hook(HookTiming::AroundEach))
            })
            .collect();
        assert_eq!(shared.len(), 1);
        let placements: Vec<_> = suites
            .iter()
            .take(2)
            .map(|&scope| (shared[0].node, Some(scope)))
            .collect();
        structure.place_hooks(&parsed.tree, &placements);
        assert_eq!(structure.hooks.len(), 6);
        let exports = crate::normal::Exports::default();
        let setting = crate::normal::Setting {
            dialect: &crate::framework::vitest::DIALECT,
            root,
            exports: &exports,
            formatting: crate::framework::Formatting::Vitest5,
        };
        let path = root.join("a.test.tsx");
        let mut projected = crate::normal::Normalizer::new(&path, parsed, setting, &structure);
        for &scope in &suites[..2] {
            assert!(!projected.hook_scheduling_safe(Some(scope)));
        }
        assert!(projected.hook_scheduling_safe(Some(suites[2])));
    });
}

/// Every effective owner of a shared deferred callback blocks hook deletion there.
#[test]
fn shared_deferred_hook_withholds_deletion_in_every_owner() {
    let source = include_str!(
        "../../../../../fixtures/oracle/caller-lifecycle-complete/shared-deferred-hooks.test.ts"
    );
    let corpus = caller(source);
    assert_eq!(corpus.tests.len(), 7);
    assert!(corpus.exclusions().is_empty(), "{:?}", corpus.exclusions());
    let outcome = owned_findings("case.test.ts", corpus);
    assert_eq!(
        outcome
            .findings
            .iter()
            .filter(|finding| finding.rule == Rule::RedundantHook)
            .count(),
        0
    );
}

/// Retaining every owner must not disable the synchronous hook-removal positive.
#[test]
fn shared_synchronous_hook_retains_deletion_control() {
    let source = include_str!(
        "../../../../../fixtures/oracle/caller-lifecycle-complete/shared-synchronous-hooks.test.ts"
    );
    let corpus = caller(source);
    assert_eq!(corpus.tests.len(), 6);
    assert!(corpus.exclusions().is_empty(), "{:?}", corpus.exclusions());
    let outcome = owned_findings("case.test.ts", corpus);
    assert!(outcome
        .findings
        .iter()
        .any(|finding| finding.rule == Rule::RedundantHook));
}

/// A source-local hook's identity does not depend on its registration route.
#[test]
fn direct_and_helper_hook_routes_share_identity() {
    let source = include_str!(
        "../../../../../fixtures/oracle/caller-lifecycle-complete/mixed-hook-routes.test.ts"
    );
    let corpus = diagnostic(source, ("runner.ts", RUNNER));
    assert_eq!(corpus.tests.len(), 4);
    assert!(corpus.exclusions().is_empty(), "{:?}", corpus.exclusions());
    for test in &corpus.tests[1..] {
        assert_eq!(contexts::keys(&corpus.tests[0]), contexts::keys(test));
    }
    assert_eq!(duplicate_count("case.test.ts", corpus), 3);
}

/// An implicitly returned mock registers a teardown invocation, not just a reset.
#[test]
fn callable_reset_return_retains_uncertainty() {
    let source = include_str!(
        "../../../../../fixtures/oracle/caller-lifecycle-complete/mock-concise-return.test.ts"
    );
    reset_return_uncertain(source);
}

/// A beforeAll reset result also registers cleanup beside a per-test registry reset.
#[test]
fn callable_all_reset_return_retains_uncertainty() {
    let source = include_str!(
        "../../../../../fixtures/oracle/caller-lifecycle-complete/mock-concise-all-return.test.ts"
    );
    reset_return_uncertain(source);
}

/// Clear, reset and restore share the proved callable-receiver return contract.
fn reset_return_uncertain(source: &str) {
    for method in ["mockClear", "mockReset", "mockRestore"] {
        assert_eq!(source.matches("mockClear").count(), 1);
        let corpus = caller(&source.replace("mockClear", method));
        assert_eq!(corpus.tests.len(), 3, "{method}");
        assert!(
            corpus
                .tests
                .iter()
                .any(|test| test.exclusion == Some(Exclusion::RegisteredElsewhere)),
            "{method}"
        );
    }
}
