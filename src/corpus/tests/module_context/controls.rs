//! Regression controls for module context.
use super::*;

/// A statement that does more than register is context: setup sequenced with a registration counts.
#[test]
pub(super) fn setup_sequenced_with_a_registration_is_module_context() {
    let file = |mode: &str| {
        format!(
            "import {{ test, expect }} from 'vitest'\n\
             ;(globalThis.mode = '{mode}', test('mode', () => {{ expect(globalThis.mode).toBe('a') }}))\n"
        )
    };
    let (a, b, c) = (file("a"), file("b"), file("a"));
    let corpora = corpora(
        &[("a.test.ts", &a), ("b.test.ts", &b), ("c.test.ts", &c)],
        &["a.test.ts", "b.test.ts", "c.test.ts"],
    );
    let key = |index: usize| corpora[index].tests[0].module_key;
    assert_ne!(key(0), key(1));
    assert_eq!(key(0), key(2));
}

/// A suite body passed by name runs while the file registers: what it writes is part of what the
/// bindings it writes are, not a test's write.
#[test]
pub(super) fn a_named_suite_body_writes_at_registration_time() {
    keys(
        "const a = { value: 0 }\nconst b = { value: 0 }\n\
         function setup() { a.value = 1 }\ndescribe('s', setup)\n\
         test('reads a', () => { expect(a.value).toBe(0) })\n\
         test('reads b', () => { expect(b.value).toBe(0) })",
        &[],
        &[("reads a", "reads b")],
    );
}

/// Check the assert module effect keys regression control.
pub(super) fn assert_module_effect_keys(corpora: &[FileCorpus]) {
    let key = |index: usize| corpora[index].tests[0].module_key;
    assert_eq!(key(0), key(1), "equal files importing one data file");
    assert_ne!(key(0), key(2), "a file that mocks differs");
    assert_ne!(key(0), key(3), "the same spelling names another file");
    assert_eq!(key(4), key(5), "one setup file imported for its effects");
    assert_ne!(
        key(4),
        key(6),
        "a setup file of the same spelling is another file"
    );
    assert_eq!(key(7), key(8), "one data file loaded dynamically");
    assert_ne!(
        key(7),
        key(9),
        "a dynamic import of the same spelling is another file"
    );
    assert!(
        corpora[10..]
            .iter()
            .all(|corpus| corpus.tests[0].exclusion.is_none()),
        "a top-level mock run in place is compared"
    );
    assert_eq!(
        key(10),
        key(11),
        "renamed `vi` and `vitest` mock in place alike"
    );
    assert_eq!(key(10), key(12), "a namespace member mocks in place too");
    assert_ne!(key(10), key(2), "`vi.mock` runs before the imports");
    assert_ne!(key(10), key(0), "a renamed mock still mocks");
    assert_ne!(
        key(10),
        key(13),
        "the same mock spelling in another folder targets another file"
    );
    assert_eq!(
        corpora[0].tests[0].key, corpora[2].tests[0].key,
        "same-file keys ignore module effects"
    );
}

/// Read the reset fixture's reader exclusion.
pub(super) fn reset_reader_exclusion(setup: &str, reader: &str) -> Option<Exclusion> {
    let tests = by_title(&format!(
        "{HEADER}import {{ beforeAll }} from 'vitest'\n\
             let wrapper = null\n\
             {setup}\n\
             test('writer', () => {{ wrapper = mount(); expect(wrapper).toBeTruthy() }})\n\
             describe('readers', () => {{ test('reader', () => {{ {reader} }}) }})"
    ));
    tests["reader"].exclusion
}

/// Check the assert conditional reset refusals regression control.
pub(super) fn assert_conditional_reset_refusals(reads: &str, order: Option<Exclusion>) {
    // Nor one that may not run: under a condition, or after a way out of the hook.
    assert_eq!(
        reset_reader_exclusion("beforeEach(() => { if (ready) wrapper = mount() })", reads),
        order
    );
    assert_eq!(
        reset_reader_exclusion(
            "beforeEach(() => { if (ready) return; wrapper = mount() })",
            reads
        ),
        order
    );
    // Nor one a helper registers for whichever suite calls it.
    assert_eq!(
        reset_reader_exclusion(
            "function setup() { beforeEach(() => { wrapper = mount() }) }",
            reads
        ),
        order
    );
    // A concise hook body runs whenever the hook does.
    assert_eq!(
        reset_reader_exclusion("beforeEach(() => (wrapper = mount()))", reads),
        None
    );
    // The reader's own assignment first, directly in its body.
    assert_eq!(
        reset_reader_exclusion("", "wrapper = mount(); expect(wrapper).toBeTruthy()"),
        None
    );
    assert_eq!(
        reset_reader_exclusion("", "expect(wrapper).toBeNull(); wrapper = mount()"),
        order
    );
    assert_eq!(
        reset_reader_exclusion(
            "",
            "if (flag) wrapper = mount(); expect(wrapper).toBeTruthy()"
        ),
        order
    );
}

/// Every entry exercised by the module-effect equivalence matrix.
pub(super) const MODULE_EFFECT_ENTRIES: &[&str] = &[
    "one/a.test.ts",
    "one/b.test.ts",
    "one/c.test.ts",
    "two/a.test.ts",
    "one/d.test.ts",
    "one/e.test.ts",
    "two/d.test.ts",
    "one/f.test.ts",
    "one/g.test.ts",
    "two/f.test.ts",
    "one/m.test.ts",
    "one/n.test.ts",
    "one/o.test.ts",
    "two/m.test.ts",
];
