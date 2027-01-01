//! Regression controls for row titles.
use super::*;

/// A participant is named the way a report spells it: the suite path, then the title, when every
/// segment is spelled; one dynamic segment leaves the whole path unnamed.
#[test]
pub(super) fn full_title_joins_the_suite_path_with_the_title_when_every_segment_is_spelled() {
    let corpus = corpora(
        &[(
            "a.test.ts",
            "import { test, describe } from 'vitest'
describe('outer', () => {
  test('inner', () => { expect(1).toBe(1) })
  const name = dynamic();
  describe(name, () => {
    test('under dynamic', () => { expect(1).toBe(1) })
  })
})
test('plain', () => { expect(1).toBe(1) })
",
        )],
        &["a.test.ts"],
    )
    .remove(0);
    let titles: HashMap<String, Option<String>> = corpus
        .tests
        .into_iter()
        .map(|test| (test.title.unwrap_or_default(), test.full_title))
        .collect();
    assert_eq!(titles["inner"].as_deref(), Some("outer > inner"));
    assert_eq!(
        titles["under dynamic"], None,
        "a dynamic suite title leaves the participant unnamed"
    );
    assert_eq!(titles["plain"].as_deref(), Some("plain"));
}

/// An options object marks a case inert the way the chain does, only for a literal `true`.
#[test]
pub(super) fn a_literal_skip_or_todo_option_marks_a_case_inert() {
    let source = "import { test, expect } from 'vitest'\n\
                  test('skipped', { skip: true }, () => { expect(1).toBe(1) })\n\
                  test('planned', { todo: true }, () => { expect(1).toBe(1) })\n\
                  test('off', { skip: false }, () => { expect(1).toBe(1) })\n\
                  test('computed', { skip: process.env.CI }, () => { expect(1).toBe(1) })\n\
                  test('timed', { timeout: 5 }, () => { expect(1).toBe(1) })\n";
    let corpus = corpora(&[("a.test.ts", source)], &["a.test.ts"]).remove(0);
    let inert: HashMap<Option<&str>, bool> = corpus
        .tests
        .iter()
        .map(|test| (test.title.as_deref(), test.inert))
        .collect();
    assert!(inert[&Some("skipped")] && inert[&Some("planned")]);
    assert!(!inert[&Some("off")] && !inert[&Some("computed")] && !inert[&Some("timed")]);
}

/// `skip` and `todo` change nothing a test checks, so they are not keyed -- but a report marks
/// the participant as inert, so the corpus carries that beside the key.
#[test]
pub(super) fn skip_marks_a_case_inert_without_changing_its_key() {
    let body = "import { test } from 'vitest'\ntest.skip('same', () => { expect(1).toBe(1) })\ntest.todo('planned')\ntest('eager', () => { expect(1).toBe(1) })\n";
    let corpus = corpora(&[("a.test.ts", body)], &["a.test.ts"]).remove(0);
    let inert: HashMap<Option<&str>, bool> = corpus
        .tests
        .iter()
        .map(|test| (test.title.as_deref(), test.inert))
        .collect();
    assert!(inert[&Some("same")]);
    assert!(inert[&Some("planned")]);
    assert!(!inert[&Some("eager")]);
    let skipped = corpora(&[("a.test.ts", body)], &["a.test.ts"])
        .remove(0)
        .tests
        .remove(0);
    let plain = corpora(
        &[(
            "a.test.ts",
            "import { test } from 'vitest'\ntest('same', () => { expect(1).toBe(1) })\n",
        )],
        &["a.test.ts"],
    )
    .remove(0)
    .tests
    .remove(0);
    assert_eq!(
        skipped.key, plain.key,
        "inertness is recorded beside the key, never inside it: skip is not what the test checks"
    );
    assert_ne!(skipped.inert, plain.inert);
}

/// Exact runtime names from the owned formatter controls; uncertain coercions must stay silent.
#[test]
pub(super) fn owned_name_formats_match_runtime_without_widening_unknowns() {
    assert_owned_names(
        include_str!("../../../../fixtures/oracle/name-collisions/formats.test.ts"),
        "formats.test.ts",
        (32, 1),
        &[
            "constant",
            "array 1,,2,3",
            "value 2",
            "for A 1",
            "for B 2",
            "index 0/1",
            "index 1/2",
            "namedTitle",
        ],
    );
}

/// A title Vitest renders differently from a literal never collides with it; `verify-titles` pins
/// every collision here to the runtime's own titles.
#[test]
pub(super) fn owned_rendering_matches_runtime_or_refuses() {
    assert_owned_names(
        include_str!("../../../../fixtures/oracle/name-collisions/rendering.test.ts"),
        "rendering.test.ts",
        (34, 0),
        &[
            "position y",
            "scalar first q",
            "index x",
            "next position y",
            "truncated 1",
            "missing undefined",
            "each null null",
            "each number 0",
        ],
    );
}

/// Dynamic table titles refuse before row proofs, retaining every case and readable-row findings.
#[test]
pub(super) fn dynamic_row_titles_refuse_before_identity_and_retain_readable_rows() {
    let source =
        include_str!("../../../../fixtures/oracle/row-identity-prerequisites/cases.test.ts");
    let corpus = owned_row_corpus(source, 12, 3);
    assert!(corpus.tests[..3].iter().all(|case| {
        case.exclusion == Some(Exclusion::UnresolvedTitle)
            && case.row_class.is_none()
            && case.name.is_none()
    }));
    assert!(corpus.tests[3..6]
        .iter()
        .all(|case| case.exclusion.is_none() && case.row_class.is_some()));
    assert_eq!(corpus.tests[3].row_class, corpus.tests[4].row_class);
    assert_ne!(corpus.tests[3].row_class, corpus.tests[5].row_class);
    assert_owned_row_findings(corpus, &[("positive 1", 2)]);
}

/// A title a `let` computes from the enclosing suite row is the one Vitest gives each strategy, so
/// a repeated row is reported within its strategy and never across strategies.
#[test]
pub(super) fn row_computed_titles_follow_each_strategy() {
    let source = include_str!("../../../../fixtures/oracle/row-computed-titles/strategies.test.ts");
    let corpus = counted_corpus(source, "cases.test.ts", 18, 0);
    let expected = strategy_title_expectations();
    assert_eq!(sorted_names(&corpus), expected);
    let outcome = owned_findings("cases.test.ts", corpus);
    let mut groups: Vec<Vec<String>> = outcome
        .findings
        .iter()
        .filter(|finding| finding.rule == crate::model::Rule::DuplicateEachRow)
        .map(|finding| finding.titles.clone())
        .collect();
    groups.sort();
    assert_eq!(
        groups,
        [
            [
                "repeat important > flex! → flex!",
                "repeat important > flex! → flex!"
            ],
            ["repeat plain > flex → flex", "repeat plain > flex → flex"],
        ]
    );
}

/// A `let` title is read only when its writes are `=` statements the declaring body runs before
/// the read, or, inside its suite callbacks, by the time it returns, under decided branches. The
/// suite row values reach titles a test spells from them.
#[test]
pub(super) fn let_titles_replay_direct_writes_and_refuse_the_rest() {
    let admitted = include_str!("../../../../fixtures/oracle/row-computed-titles/admitted.test.ts");
    let corpus = counted_corpus(admitted, "cases.test.ts", 11, 0);
    assert_eq!(
        sorted_names(&corpus),
        [
            "module > module after",
            "outer > inner > nested after",
            "plain let",
            "second",
            "x > base-x",
            "x > x",
            "x > x as template",
            "y > base-other",
            "y > y",
            "y > y as template",
            "é-é𝒳",
        ]
    );
    let refused = include_str!("../../../../fixtures/oracle/row-computed-titles/refusals.test.ts");
    let corpus = counted_corpus(refused, "cases.test.ts", 11, 11);
    assert!(corpus
        .tests
        .iter()
        .all(|case| case.exclusion == Some(Exclusion::UnresolvedTitle) && case.name.is_none()));
    // A module that may replace `replaceAll` keeps its runtime title unknown.
    let patched = include_str!("../../../../fixtures/oracle/row-computed-titles/patched.test.ts");
    let corpus = counted_corpus(patched, "cases.test.ts", 1, 1);
    assert_eq!(corpus.tests[0].exclusion, Some(Exclusion::UnresolvedTitle));
    // A suite callback a sibling writes in, a body that may return early or that awaits, and a
    // callback that runs while the body does.
    let deferred = include_str!("../../../../fixtures/oracle/row-computed-titles/deferred.test.ts");
    let corpus = counted_corpus(deferred, "cases.test.ts", 6, 5);
    assert_eq!(
        corpus
            .tests
            .iter()
            .filter(|case| case.exclusion == Some(Exclusion::UnresolvedTitle))
            .count(),
        5
    );
}
