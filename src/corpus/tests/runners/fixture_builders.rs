//! Outcomes for ordinary and unresolved fixture-builder registrations.

use super::*;

/// A quoted import retains its registration identity and the direct duplicate pair.
#[test]
fn receiver_proof_does_not_reserve_an_export_name() {
    let name = "named.test.ts";
    let source = include_str!("../../../../fixtures/oracle/receiver-export-names/named.test.ts");
    let provider = include_str!("../../../../fixtures/oracle/receiver-export-names/provider.ts");
    let corpus = corpora(&[("provider.ts", provider), (name, source)], &[name]).remove(0);
    assert_eq!(corpus.tests.len(), 3, "{name}");
    assert_fixture_builder_outcome(corpus, name, &[], ["direct left", "direct right"]);
}

/// A stored tagged fixture builder requires receiver proof. Ordinary tagged builders still work.
#[test]
fn tagged_fixture_builder_requires_a_tracked_receiver() {
    let replace =
        include_str!("../../../../fixtures/oracle/tagged-fixture-builders/replace-extend.ts");
    let neutral = include_str!("../../../../fixtures/oracle/tagged-fixture-builders/neutral.ts");
    for (name, source, excluded) in [
        (
            "replaced.test.ts",
            include_str!("../../../../fixtures/oracle/tagged-fixture-builders/replaced.test.ts"),
            &[Exclusion::RegisteredElsewhere][..],
        ),
        (
            "neutral.test.ts",
            include_str!("../../../../fixtures/oracle/tagged-fixture-builders/neutral.test.ts"),
            &[][..],
        ),
        (
            "ordinary.test.ts",
            include_str!("../../../../fixtures/oracle/tagged-fixture-builders/ordinary.test.ts"),
            &[][..],
        ),
    ] {
        let corpus = corpora(
            &[
                ("replace-extend.ts", replace),
                ("neutral.ts", neutral),
                (name, source),
            ],
            &[name],
        )
        .remove(0);
        assert_eq!(corpus.tests.len(), 3, "{name}");
        assert_fixture_builder_outcome(corpus, name, excluded, ["direct left", "direct right"]);
    }
}

/// Inline fixture calls refuse unproved receivers while preserving the direct duplicate pair.
#[test]
fn inline_fixture_registration_requires_a_tracked_receiver() {
    let uncertain = &[Exclusion::RegisteredElsewhere][..];
    assert_fixture_receiver_outcomes(&[
        (
            "inline--neutral-import.test.ts",
            include_str!(
                "../../../../fixtures/oracle/stored-builder-routes/inline--neutral-import.test.ts"
            ),
            &[][..],
        ),
        (
            "inline--replacing-import.test.ts",
            include_str!(
                "../../../../fixtures/oracle/stored-builder-routes/inline--replacing-import.test.ts"
            ),
            uncertain,
        ),
        (
            "inline--neutral-dynamic-import.test.ts",
            include_str!(
                "../../../../fixtures/oracle/stored-builder-routes/inline--neutral-dynamic-import.test.ts"
            ),
            uncertain,
        ),
        (
            "inline--replacing-dynamic-import.test.ts",
            include_str!(
                "../../../../fixtures/oracle/stored-builder-routes/inline--replacing-dynamic-import.test.ts"
            ),
            uncertain,
        ),
    ]);
}

/// Only the inline calls with a positive or unproved loop population are unresolved.
#[test]
fn inline_fixture_escapes_keep_registration_population() {
    let name = "inline-loops--replacing-import.test.ts";
    let source = include_str!(
        "../../../../fixtures/oracle/stored-builder-routes/inline-loops--replacing-import.test.ts"
    );
    let replace =
        include_str!("../../../../fixtures/oracle/stored-builder-routes/replace-extend.ts");
    let corpus = corpora(&[("replace-extend.ts", replace), (name, source)], &[name]).remove(0);
    let unresolved: Vec<_> = corpus
        .tests
        .iter()
        .filter(|case| case.exclusion == Some(Exclusion::RegisteredElsewhere))
        .map(|case| case.span.start_byte as usize)
        .collect();
    let expected = [
        "test.extend({})('positive loop'",
        "test.extend({})('unproved loop'",
    ]
    .map(|anchor| {
        source
            .find(anchor)
            .expect("fixture has both inline controls")
    });
    assert_eq!(
        unresolved, expected,
        "only nonempty or unproved calls remain"
    );
    assert_eq!(corpus.tests.len(), 4);
    assert_fixture_builder_outcome(
        corpus,
        name,
        &[Exclusion::RegisteredElsewhere; 2],
        ["direct left", "direct right"],
    );
}

/// A dynamic import leaves a stored builder unresolved while the static control stays comparable.
#[test]
fn stored_sequence_unknown_receiver_reports_incomplete_analysis() {
    assert_fixture_receiver_outcomes(&[
        (
            "sequence--neutral-dynamic-import.test.ts",
            include_str!(
                "../../../../fixtures/oracle/stored-builder-routes/sequence--neutral-dynamic-import.test.ts"
            ),
            &[Exclusion::RegisteredElsewhere][..],
        ),
        (
            "sequence--neutral-import.test.ts",
            include_str!(
                "../../../../fixtures/oracle/stored-builder-routes/sequence--neutral-import.test.ts"
            ),
            &[][..],
        ),
        (
            "sequence--replacing-dynamic-import.test.ts",
            include_str!(
                "../../../../fixtures/oracle/stored-builder-routes/sequence--replacing-dynamic-import.test.ts"
            ),
            &[Exclusion::RegisteredElsewhere][..],
        ),
    ]);
}

/// Each owned fixture runs with the same project companions as the collection oracle.
fn assert_fixture_receiver_outcomes(cases: &[(&str, &str, &[Exclusion])]) {
    let neutral = include_str!("../../../../fixtures/oracle/stored-builder-routes/neutral.ts");
    let replace =
        include_str!("../../../../fixtures/oracle/stored-builder-routes/replace-extend.ts");
    for &(name, source, expected) in cases {
        let corpus = corpora(
            &[
                ("neutral.ts", neutral),
                ("replace-extend.ts", replace),
                (name, source),
            ],
            &[name],
        )
        .remove(0);
        assert_eq!(corpus.tests.len(), 3, "{name}");
        assert_fixture_builder_outcome(corpus, name, expected, ["direct left", "direct right"]);
    }
}

/// An empty stored builder has an ordinary callback, including its effects on sibling tests.
#[test]
fn stored_sequence_empty_builder_preserves_independent_duplicates() {
    for (name, source, count, order_dependent, pair) in [
        (
            "sequence--control.test.ts",
            include_str!(
                "../../../../fixtures/oracle/stored-builder-routes/sequence--control.test.ts"
            ),
            3,
            0,
            ["direct left", "direct right"],
        ),
        (
            "shared-state.test.ts",
            include_str!(
                "../../../../fixtures/oracle/stored-sequence-registration/shared-state.test.ts"
            ),
            5,
            2,
            ["independent left", "independent right"],
        ),
    ] {
        let corpus = corpora(&[(name, source)], &[name]).remove(0);
        let excluded = vec![Exclusion::OrderDependentState; order_dependent];
        assert_eq!(corpus.tests.len(), count, "{name}");
        assert_fixture_builder_outcome(corpus, name, &excluded, pair);
    }
}

/// Pin the fixture-builder exclusions and exact independent duplicate.
fn assert_fixture_builder_outcome(
    corpus: FileCorpus,
    name: &str,
    expected: &[Exclusion],
    pair: [&str; 2],
) {
    let excluded: Vec<_> = corpus
        .tests
        .iter()
        .filter_map(|case| case.exclusion)
        .collect();
    assert_eq!(excluded, expected, "{name}");
    let findings = findings_in(corpus, name);
    assert_eq!(findings.len(), 1, "{name}: {findings:?}");
    assert_eq!(findings[0].rule, Rule::DuplicateTest);
    assert_eq!(findings[0].titles, pair);
}
