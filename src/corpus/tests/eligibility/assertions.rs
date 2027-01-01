//! Regression controls for eligibility.
use super::*;

/// A suite adds its hooks, statements and modifiers to its tests' keys; how deep it nests adds
/// nothing.
#[test]
pub(super) fn suite_context_is_what_a_suite_adds_not_how_deep_it_is() {
    keys(
        "describe('one', () => { test('a', () => { expect(x()).toBe(1) }) })\n\
         describe('two', () => { describe('deeper', () => { test('b', () => { expect(x()).toBe(1) }) }) })\n\
         describe('hooked', () => { beforeEach(() => { reset() }); test('c', () => { expect(x()).toBe(1) }) })\n\
         describe('around', () => { aroundEach(async (run) => { await run() }); test('d', () => { expect(x()).toBe(1) }) })\n\
         describe('env', () => { process.env.MODE = 'x'; test('e', () => { expect(x()).toBe(1) }) })\n\
         describe('stub', () => { vi.stubEnv('MODE', 'x'); test('f', () => { expect(x()).toBe(1) }) })\n\
         describe('scoped', () => { test.scoped({ mode: 'x' }); test('g', () => { expect(x()).toBe(1) }) })\n\
         describe('declares', () => { const local = 1; test('h', () => { expect(x()).toBe(1) }) })\n\
         describe.skipIf(ci)('conditional', () => { test('i', () => { expect(x()).toBe(1) }) })\n\
         describe.fails('inverted', () => { test('j', () => { expect(x()).toBe(1) }) })",
        &[("a", "b"), ("a", "h")],
        &[
            ("a", "c"),
            ("a", "d"),
            ("a", "e"),
            ("a", "f"),
            ("a", "g"),
            ("e", "f"),
            ("a", "i"),
            ("a", "j"),
        ],
    );
}

/// Modifiers and options key a test when they change its outcome, not when they only schedule it.
#[test]
pub(super) fn modifiers_and_options_key_what_changes_the_outcome() {
    keys(
        "test('a', () => { expect(x()).toBe(1) })\n\
         test.skip('b', () => { expect(x()).toBe(1) })\n\
         test('c', { timeout: 10 }, () => { expect(x()).toBe(1) })\n\
         test.fails('d', () => { expect(x()).toBe(1) })\n\
         test('e', { fails: true }, () => { expect(x()).toBe(1) })",
        &[("a", "b"), ("a", "c"), ("d", "e")],
        &[("a", "d")],
    );
}

/// Check the assert individual exclusion reasons regression control.
pub(super) fn assert_individual_exclusion_reasons(tests: HashMap<String, TestCase>) {
    let exclusion = |title: &str| tests[title].exclusion;
    assert_eq!(exclusion("callback"), None);
    assert_eq!(exclusion("empty"), Some(Exclusion::EmptyBody));
    assert_eq!(exclusion("no callback"), Some(Exclusion::NoCallback));
    assert_eq!(exclusion("todo"), Some(Exclusion::NoCallback));
    assert_eq!(
        exclusion("inside"),
        Some(Exclusion::RegisteredInsideFunction)
    );
    assert_eq!(
        exclusion("iterated"),
        None,
        "an iteration callback runs while the file loads"
    );
    assert_eq!(exclusion("reader"), Some(Exclusion::OrderDependentState));
    assert_eq!(
        exclusion("writer"),
        None,
        "only the writer reads its own write"
    );
    assert_eq!(
        exclusion("reset"),
        None,
        "a hook that resets is idempotent per test"
    );
    // The callback is the function, wherever a timeout or options put it.
    assert_eq!(exclusion("timed empty"), Some(Exclusion::EmptyBody));
    assert_eq!(exclusion("options only"), Some(Exclusion::NoCallback));
    // A callback passed by name is refused, whatever it is bound to.
    assert_eq!(exclusion("named empty"), Some(Exclusion::NamedCallback));
    assert_eq!(exclusion("named reader"), Some(Exclusion::NamedCallback));
    assert_eq!(exclusion("timed"), None);
    assert_eq!(exclusion("options first"), None);
    assert_eq!(tests["options first"].key, tests["callback"].key);
    assert_eq!(exclusion("imported"), Some(Exclusion::NamedCallback));
}
