//! Regression controls for eligibility.
use super::*;

/// The same owned source the collection oracle runs: names, rows and scope; empty tests and todos
/// stay excluded from comparison and still collide by name.
#[test]
pub(super) fn owned_name_collisions_keep_distinct_rows_and_exclusions() {
    assert_owned_names(
        include_str!("../../../../fixtures/oracle/name-collisions/cases.test.ts"),
        "cases.test.ts",
        (18, 4),
        &[
            "collision",
            "round 1",
            "round 2",
            "object [object Object]",
            "held",
            "empty",
        ],
    );
}

/// Each exclusion comes from one cause, and its one-edit neighbour is compared.
#[test]
pub(super) fn each_reason_has_one_cause() {
    let tests = by_title(&format!(
        "{HEADER}test('callback', () => {{ expect(1).toBe(1) }})\n\
         test('empty', () => {{}})\n\
         test('no callback')\n\
         test.todo('todo')\n\
         function later() {{ test('inside', () => {{ expect(1).toBe(1) }}) }}\n\
         [1].forEach(() => test('iterated', () => {{ expect(1).toBe(1) }}))\n\
         let shared = 0\n\
         let reset = 0\n\
         beforeEach(() => {{ reset = 0 }})\n\
         test('writer', () => {{ shared = 1; expect(1).toBe(1) }})\n\
         test('reader', () => {{ expect(shared).toBe(0) }})\n\
         test('reset', () => {{ expect(reset).toBe(0) }})\n\
         test('timed empty', () => {{}}, 1000)\n\
         test('options only', {{ retry: 2 }})\n\
         function blank() {{}}\n\
         const reads = () => {{ expect(shared).toBe(0) }}\n\
         test('named empty', blank)\n\
         test('named reader', reads, 1000)\n\
         test('timed', () => {{ expect(1).toBe(1) }}, 1000)\n\
         test('options first', {{ retry: 2 }}, () => {{ expect(1).toBe(1) }})\n\
         import {{ check }} from './check'\n\
         test('imported', check)"
    ));
    assert_individual_exclusion_reasons(tests);
}

/// A test refused only for its callback keeps the name the compared path gives; a registration a
/// function places, or a callback a spread may hide, has none.
#[test]
pub(super) fn callback_exclusions_keep_their_names() {
    let tests = by_title(
        "import { describe, expect, test } from 'vitest'\n\
         describe('suite', () => { test('empty', () => {}); test.todo('todo') })\n\
         test(function titled() { throw Error('never runs') })\n\
         test.each([1])('row %i', () => {})\n\
         test('compared', () => { expect(1).toBe(1) })\n\
         Promise.resolve().then(() => test('deferred'))\n\
         test('spread', ...[])\n",
    );
    assert_eq!(tests.len(), 7, "{:?}", tests.keys());
    let named = |title: &str| {
        let test = &tests[title];
        (
            test.exclusion,
            test.name.as_ref().map(|name| name.join(" > ")),
        )
    };
    let name = |text: &str| Some(text.to_owned());
    assert_eq!(
        named("empty"),
        (Some(Exclusion::EmptyBody), name("suite > empty"))
    );
    assert_eq!(
        named("todo"),
        (Some(Exclusion::NoCallback), name("suite > todo"))
    );
    assert_eq!(
        named("titled"),
        (Some(Exclusion::NoCallback), name("titled"))
    );
    assert_eq!(
        named("row %i#0"),
        (Some(Exclusion::EmptyBody), name("row 1"))
    );
    assert_eq!(named("compared"), (None, name("compared")));
    assert_eq!(named("deferred"), (Some(Exclusion::NoCallback), None));
    assert_eq!(named("spread"), (Some(Exclusion::UnreadableCallback), None));
    // Vitest marks a test with no callback `todo`, written as `.todo` or not; an empty one runs.
    let inert = |title: &str| tests[title].inert;
    assert!(inert("titled") && inert("todo") && inert("deferred"));
    assert!(!inert("empty") && !inert("compared"));
}

/// A test is proved to run only when no chain or option of it or an enclosing suite can skip or
/// todo it; an option read from a value may.
#[test]
pub(super) fn may_skip_follows_skip_and_todo_through_options_and_suites() {
    let tests = by_title(
        "import { describe, expect, test } from 'vitest';\n\
         const off = true; const skip = true;\n\
         test('bound', { skip: off }, () => { expect(1).toBe(1) });\n\
         test('bound todo', { todo: off }, () => { expect(1).toBe(1) });\n\
         test('shorthand', { skip }, () => { expect(1).toBe(1) });\n\
         test('literal', { skip: true }, () => { expect(1).toBe(1) });\n\
         test('chained', { retry: 1 }, () => { expect(1).toBe(1) });\n\
         test.skip('chain', () => { expect(1).toBe(1) });\n\
         test('runs', { skip: false, todo: false }, () => { expect(1).toBe(1) });\n\
         test('plain', () => { expect(1).toBe(1) });\n\
         describe('pending', { todo: true }, () => { test('in pending', () => { expect(1).toBe(1) }) });\n\
         describe('held', { skip: off }, () => { test('in held', () => { expect(1).toBe(1) }) });\n\
         describe.skip('skipped', () => { describe('inner', () => { test('in skipped', () => { expect(1).toBe(1) }) }) });\n\
         describe('open', { skip: false }, () => { test('in open', () => { expect(1).toBe(1) }) });\n",
    );
    assert_eq!(tests.len(), 12, "{:?}", tests.keys());
    assert!(tests.values().all(|test| test.exclusion.is_none()));
    let may_skip = |title: &str| tests[title].may_skip;
    for title in [
        "bound",
        "bound todo",
        "shorthand",
        "literal",
        "chain",
        "in pending",
        "in held",
        "in skipped",
    ] {
        assert!(may_skip(title), "{title}");
    }
    for title in ["chained", "runs", "plain", "in open"] {
        assert!(!may_skip(title), "{title}");
    }
    // A literal skip or todo is `inert` on the test or any suite around it; one read from a value
    // is not.
    for title in ["literal", "chain", "in pending", "in skipped"] {
        assert!(tests[title].inert, "{title}");
    }
    for title in [
        "bound",
        "bound todo",
        "shorthand",
        "in held",
        "in open",
        "plain",
    ] {
        assert!(!tests[title].inert, "{title}");
    }
}

/// A scoped mock changes dynamic imports at runtime, so no test in its file is comparable.
#[test]
pub(super) fn non_hoisted_mock_excludes_the_file_but_hoisted_mock_controls_remain_comparable() {
    let scoped = counted_corpus(
        "import { test, expect, vi } from 'vitest';\n\
         test('first', async () => { vi.doMock('./dep', () => ({ value: 1 })); expect(1).toBe(1) });\n\
         test('second', () => { expect(1).toBe(1) });\n",
        "scoped.test.ts",
        2,
        2,
    );
    assert!(scoped
        .tests
        .iter()
        .all(|test| test.exclusion == Some(Exclusion::NonHoistedMock)));
    assert_eq!(scoped.context_refusals, [Exclusion::NonHoistedMock]);

    let hoisted = counted_corpus(
        "import { test, expect, vi } from 'vitest';\n\
         vi.mock('./dep', () => ({ value: 1 }));\n\
         test('first', () => { expect(1).toBe(1) });\n\
         test('second', () => { expect(1).toBe(1) });\n",
        "hoisted.test.ts",
        2,
        0,
    );
    assert!(hoisted.context_refusals.is_empty());
}

/// Context values that need evaluation are visibly refused instead of sharing a made-up context.
#[test]
pub(super) fn unreadable_mock_factories_and_fixtures_exclude_their_file() {
    let mock = counted_corpus(
        "import { test, vi } from 'vitest'; import { factory } from './factory';\n\
         vi.mock('./dep', factory); test('a', () => {});",
        "mock.test.ts",
        1,
        1,
    );
    assert_eq!(
        mock.tests[0].exclusion,
        Some(Exclusion::UnreadableMockFactory)
    );
    assert_eq!(mock.context_refusals, [Exclusion::UnreadableMockFactory]);

    // The imported module must exist: a missing one could replace `base.extend`.
    let fixture = corpora(
        &[
            (
                "fixture.test.ts",
                "import { test as base } from 'vitest'; import { makeDb } from './db';\n\
                 const test = base.extend({ db: makeDb() }); test('a', () => {});",
            ),
            ("db.ts", "export const makeDb = () => ({});"),
        ],
        &["fixture.test.ts"],
    )
    .remove(0);
    assert_eq!(fixture.tests.len(), 1);
    assert_eq!(
        fixture.tests[0].exclusion,
        Some(Exclusion::UnreadableFixture)
    );
    assert_eq!(fixture.context_refusals, [Exclusion::UnreadableFixture]);
}
