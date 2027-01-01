//! Regression controls for row titles.
use super::*;

/// The owned runtime source pins input equality, observability and rendering as final findings.
#[test]
pub(super) fn owned_duplicate_rows_require_proven_inputs_and_keep_every_group() {
    let source = include_str!("../../../../fixtures/oracle/duplicate-rows/cases.test.ts");
    let corpus = owned_row_corpus(source, 75, 2);
    assert_eq!(
        corpus
            .tests
            .iter()
            .filter(|case| case.row_class.is_some())
            .count(),
        57
    );
    let expected = [
        ("scalar 1", 2),
        ("ignored 1", 2),
        ("rest repeat", 2),
        ("whole 3 4", 2),
        ("object", 2),
        ("groups 1", 2),
        ("groups 2", 2),
        ("spanning", 2),
        ("spanning", 2),
        ("cluster", 5),
        ("primitive 7", 2),
        ("literal array", 2),
        ("empty row", 2),
        ("unicode é😀", 2),
        ("encoded title \u{fffd}d800", 2),
        ("whole const 1", 2),
    ];
    assert_owned_row_findings(corpus, &expected);
}

/// Erased wrappers and outer holes preserve the runtime's rows, names and input distinctions.
#[test]
pub(super) fn owned_wrapped_sparse_tables_keep_rows_and_original_indexes() {
    let source = include_str!("../../../../fixtures/oracle/wrapped-sparse-tables/cases.test.ts");
    let corpus = owned_row_corpus(source, 40, 2);
    let indexes = |line| {
        corpus
            .tests
            .iter()
            .filter(|case| case.span.start.line == line)
            .map(|case| case.row.unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(indexes(14), [1, 3, 4]);
    assert_eq!(indexes(15), [1, 3, 4]);
    assert_eq!(indexes(19), [0, 2], "undefined is not an elision");
    assert_eq!(indexes(25), [1, 3], "exclusions keep physical indexes too");
    let titles: Vec<_> = corpus
        .tests
        .iter()
        .filter(|case| matches!(case.span.start.line, 16 | 17))
        .map(|case| case.name.as_ref().unwrap().join(" > "))
        .collect();
    assert_eq!(
        titles,
        [
            "each index 1 position 2",
            "each index 3 position 4",
            "for index 1 position 2",
            "for index 3 position 4"
        ]
    );
    let expected = [
        "plain 1",
        "const 3",
        "satisfies 5",
        "asserted 7",
        "nonnull 9",
        "nested 11",
        "whole 13",
        "sparse scalar 15",
        "sparse spread 17",
        "sparse whole 19",
    ];
    assert_owned_row_findings(corpus, &expected.map(|title| (title, 2)));
}

/// Repeated mock aliases in the owned project retain the exact duplicate with bounded resolution.
#[test]
pub(super) fn mock_alias_corpus_keeps_the_finding_with_one_lookup_per_binding() {
    let source =
        include_str!("../../../../fixtures/recall/duplicate-test-with-mock-aliases/case.test.ts");
    let dep = include_str!("../../../../fixtures/recall/duplicate-test-with-mock-aliases/dep.ts");
    crate::inventory::take_mock_bindings();
    let corpus = corpora(
        &[("case.test.ts", source), ("dep.ts", dep)],
        &["case.test.ts"],
    )
    .remove(0);
    assert_eq!(corpus.tests.len(), 3);
    assert!(corpus.tests.iter().all(|case| case.exclusion.is_none()));
    let findings = owned_findings("case.test.ts", corpus).findings;
    let [duplicate] = findings.as_slice() else {
        panic!("expected one duplicate, got {findings:?}");
    };
    assert_eq!(duplicate.rule, crate::model::Rule::DuplicateTest);
    assert_eq!(
        duplicate.titles,
        ["reads the value", "reads the same value"]
    );
    assert_eq!(crate::inventory::take_mock_bindings(), 4);
}

/// A derived suite table has no proven prefix yet; a direct suite retains row detection.
#[test]
pub(super) fn row_names_refuse_derived_suite_prefixes() {
    let source = format!("{HEADER}\nconst suite = describe.each(['a', 'b']);\n\
        suite('scope %s', () => {{ test.each([[1], [1]])('row', value => expect(value).toBe(1)) }});\n\
        describe('scope', () => {{ test.each([[1], [1]])('row', value => expect(value).toBe(1)) }});\n\
        import {{ suite as imported }} from './suite';\n\
        imported('imported %s', () => {{ test.each([[1], [1]])('row', value => expect(value).toBe(1)) }});");
    let corpus = corpora(
        &[
            ("cases.test.ts", &source),
            (
                "suite.ts",
                "import { describe } from 'vitest'; export const suite = describe.each(['a', 'b'])",
            ),
        ],
        &["cases.test.ts"],
    )
    .remove(0);
    assert_eq!(corpus.tests.len(), 7);
    assert_eq!(
        corpus
            .tests
            .iter()
            .filter(|case| case.exclusion == Some(Exclusion::RegisteredElsewhere))
            .count(),
        1
    );
    assert_eq!(
        corpus
            .tests
            .iter()
            .filter(|case| case.row.is_some())
            .count(),
        6
    );
    let findings = owned_findings("cases.test.ts", corpus).findings;
    let rows: Vec<_> = findings
        .iter()
        .filter(|finding| finding.rule == crate::model::Rule::DuplicateEachRow)
        .collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].titles, ["scope > row", "scope > row"]);
}

/// Spell every expected strategy title independently of the renderer.
pub(super) fn strategy_title_expectations() -> Vec<String> {
    let mut expected = Vec::new();
    for (strategy, format) in [
        ("default", "{}"),
        ("with-variant", "focus:{}"),
        ("important", "{}!"),
        ("prefix", "tw:{}"),
    ] {
        let spell = |candidate: &str| format.replace("{}", candidate);
        for (index, (input, output)) in [("flex", "flex"), ("grid", "block"), ("flex", "flex")]
            .into_iter()
            .enumerate()
        {
            expected.push(format!(
                "{strategy} > {} → {} ({index})",
                spell(input),
                spell(output)
            ));
        }
    }
    // A title without `%#`, so its repeated row is reported.
    for strategy in ["plain", "important"] {
        let mark = if strategy == "plain" { "" } else { "!" };
        for (input, output) in [("flex", "flex"), ("grid", "block"), ("flex", "flex")] {
            expected.push(format!(
                "repeat {strategy} > {input}{mark} → {output}{mark}"
            ));
        }
    }
    expected.sort();
    expected
}
