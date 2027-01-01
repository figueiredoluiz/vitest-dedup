//! Regression controls for factory transforms.
use super::*;

/// Returned factories refuse defaults and transforms whose actual JavaScript result is unmodeled.
#[test]
pub(super) fn returned_factories_refuse_inherited_defaults_and_async_transforms() {
    assert_inherited_factory_defaults();
    assert_nested_factory_defaults();
    assert_async_factory_transforms();
    assert_unproved_factory_default_calls();
    assert_effectful_factory_conditions();
    assert_mutable_factory_parameters();
    assert_captured_factory_results();
    assert_nested_callable_factory();
    assert_sibling_factory_mutation();
    assert_redeclared_factory_transform();
}

/// Direct runner expansion retains JavaScript's harmless arity differences and refuses a
/// parameter whose runtime binding is replaced by a hoisted declaration.
#[test]
pub(super) fn returned_transform_aliases_require_initialized_bindings() {
    for (setup, admitted) in [
        ("const second=only;", true),
        ("const second=first;const first=only;", false),
    ] {
        let factory = format!(
            "import {{test,expect}} from 'vitest';import {{only}} from './only';\
             export function make(){{{setup}return {{cases:{{read:()=>\
             second(test)('alias',()=>expect(1).toBe(1))}}}}}}"
        );
        let corpus = corpora(
            &[
                (
                    "alias.test.ts",
                    "import {make} from './factory';const r=make();r.cases.read()",
                ),
                ("factory.ts", &factory),
                ("only.ts", "export function only(fn){return fn}"),
            ],
            &["alias.test.ts"],
        )
        .remove(0);
        if admitted {
            assert_eq!(corpus.tests.len(), 1, "{:?}", corpus.tests);
            assert_eq!(corpus.tests[0].exclusion, None);
        } else {
            assert_eq!(corpus.tests.len(), 2, "{:?}", corpus.tests);
            assert!(corpus
                .tests
                .iter()
                .all(|case| case.exclusion == Some(Exclusion::RegisteredElsewhere)));
        }
    }
}

/// Mutation facts cross factory instances and empty local factories still execute their setup.
#[test]
pub(super) fn returned_batches_share_mutation_and_require_initialized_factories() {
    let factory = include_str!("../../../../fixtures/oracle/factory-batch-mutation/factory.ts");
    let results = corpora(
        &[
            (
                "a.test.ts",
                include_str!("../../../../fixtures/oracle/factory-batch-mutation/a.test.ts"),
            ),
            (
                "b.test.ts",
                include_str!("../../../../fixtures/oracle/factory-batch-mutation/b.test.ts"),
            ),
            ("factory.ts", factory),
        ],
        &["a.test.ts", "b.test.ts"],
    );
    assert_mutation_reader(&results);
    let reversed = corpora(
        &[
            (
                "reversed.test.ts",
                include_str!("../../../../fixtures/oracle/factory-batch-mutation/reversed.test.ts"),
            ),
            ("factory.ts", factory),
        ],
        &["reversed.test.ts"],
    )
    .remove(0);
    assert_eq!(reversed.tests.len(), 2);
    assert_eq!(
        reversed.tests[0].exclusion,
        Some(Exclusion::OrderDependentState)
    );
    assert_factory_initialization();
}

/// Captured setup strings must pay for every leaf's rendered substitutions.
#[test]
pub(super) fn returned_factory_capture_work_refuses_amplification() {
    let factory = include_str!("../../../../fixtures/oracle/factory-resource-work/copies.ts");
    let caller = include_str!("../../../../fixtures/oracle/factory-resource-work/copies.test.ts");
    let analyze = |factory: &str, caller: &str| {
        corpora(
            &[("copies.ts", factory), ("case.test.ts", caller)],
            &["case.test.ts"],
        )
        .remove(0)
    };
    let refused = analyze(factory, caller);
    assert_eq!(refused.tests.len(), 2, "{:?}", refused.tests);
    assert!(refused.tests.iter().all(|case| case.exclusion.is_some()));
    let caller =
        include_str!("../../../../fixtures/oracle/factory-resource-work/copies-control.test.ts");
    let retained = analyze(factory, caller);
    assert_eq!(retained.tests.len(), 2, "{:?}", retained.tests);
    assert!(retained.tests.iter().all(|case| case.exclusion.is_none()));
    assert_eq!(retained.tests[0].key, retained.tests[1].key);
    let outcome = owned_findings("case.test.ts", retained);
    assert!(outcome
        .findings
        .iter()
        .any(|finding| finding.rule == crate::model::Rule::DuplicateTest));
}

/// Proved local returned leaves use their invocation frames exactly once.
#[test]
pub(super) fn returned_local_leaves_preserve_equal_and_conflicting_frames() {
    let source = include_str!("../../../../fixtures/oracle/factory-local-leaves/case.test.ts");
    for source in [
        source,
        include_str!("../../../../fixtures/oracle/factory-local-leaves/const.test.ts"),
        include_str!("../../../../fixtures/oracle/factory-local-leaves/overload.test.ts"),
        include_str!("../../../../fixtures/oracle/factory-local-leaves/unused.test.ts"),
    ] {
        let corpus = corpora(&[("case.test.ts", source)], &["case.test.ts"]).remove(0);
        assert_eq!(corpus.tests.len(), 3, "{:?}", corpus.tests);
        assert!(corpus.tests.iter().all(|case| case.exclusion.is_none()));
        assert_eq!(corpus.tests[0].key, corpus.tests[1].key);
        assert_ne!(corpus.tests[0].key, corpus.tests[2].key);
        let outcome = owned_findings("case.test.ts", corpus);
        let duplicates: Vec<_> = outcome
            .findings
            .iter()
            .filter(|finding| finding.rule == crate::model::Rule::DuplicateTest)
            .collect();
        assert_eq!(duplicates.len(), 1, "{:?}", outcome.findings);
    }
    for source in [
        format!("{source}\nconst escaped=make"),
        source.replace("a.read()", "make=()=>({read:()=>{}});a.read()"),
    ] {
        let corpus = corpora(&[("case.test.ts", &source)], &["case.test.ts"]).remove(0);
        assert!(!corpus.tests.is_empty());
        assert!(corpus.tests.iter().any(|case| case.exclusion.is_some()));
        assert_rule_absent(
            owned_findings("case.test.ts", corpus),
            crate::model::Rule::DuplicateTest,
        );
    }
}

/// Derived conditions retain discovery and identity while controlling hook activation.
#[test]
pub(super) fn derived_conditional_registration_preserves_activation() {
    let factory =
        include_str!("../../../../fixtures/oracle/factory-conditional-activation/factory.ts");
    let source =
        include_str!("../../../../fixtures/oracle/factory-conditional-activation/case.test.ts");
    for (input, truthy) in [
        ("false", false),
        ("true", true),
        ("0", false),
        ("-0", false),
        ("null", false),
        ("''", false),
        ("1", true),
        ("-2", true),
        ("'x'", true),
    ] {
        let caller = source.replace("make(false)", &format!("make({input})"));
        let corpus = factory_corpus(factory, &caller);
        assert_eq!(corpus.tests.len(), 4, "{input}: {:?}", corpus.tests);
        assert!(corpus.tests.iter().all(|case| case.exclusion.is_none()));
        for (case, inert) in corpus.tests.iter().zip([!truthy, truthy, false, true]) {
            assert_eq!(case.inert, inert, "{input}: {:?}", corpus.tests);
            assert_eq!(case.witnesses_hooks(), !inert, "{input}");
        }
        if !truthy {
            assert_ne!(corpus.tests[0].key, corpus.tests[2].key, "{input}");
        }
    }
}

/// An ordinary imported reader observes writes registered by a factory in the same module.
#[test]
pub(super) fn ordinary_runner_frames_share_factory_mutation_facts() {
    let results = corpora(
        &[
            (
                "a.test.ts",
                include_str!("../../../../fixtures/oracle/factory-mixed-mutation/a.test.ts"),
            ),
            (
                "b.test.ts",
                include_str!("../../../../fixtures/oracle/factory-mixed-mutation/b.test.ts"),
            ),
            (
                "factory.ts",
                include_str!("../../../../fixtures/oracle/factory-mixed-mutation/factory.ts"),
            ),
        ],
        &["a.test.ts", "b.test.ts"],
    );
    assert_mutation_reader(&results);
}
