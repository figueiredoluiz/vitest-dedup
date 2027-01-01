//! Regression controls for module context.
use super::*;

/// A cross-file key carries what its file runs while loading; a same-file key does not.
#[test]
pub(super) fn cross_file_keys_carry_what_each_file_does_while_loading() {
    let body = "test('t', () => { expect(data).toBeTruthy() })";
    let plain =
        format!("import {{ test, expect }} from 'vitest'\nimport data from './data.json'\n{body}");
    let mocked = format!("import {{ test, expect, vi }} from 'vitest'\nimport data from './data.json'\nvi.mock('./x')\n{body}");
    // Vitest hoists only `vi.mock` as spelled: through another binding the call runs in place.
    let renamed = format!("import {{ test, expect, vi as tools }} from 'vitest'\nimport data from './data.json'\ntools.mock('./x')\n{body}");
    // The same mock from another folder, loading the same data file: only the target differs.
    let elsewhere = renamed.replace("'./data.json'", "'../one/data.json'");
    let alias = format!("import {{ test, expect, vitest as tools }} from 'vitest'\nimport data from './data.json'\ntools.mock('./x')\n{body}");
    let namespace = format!("import {{ test, expect }} from 'vitest'\nimport * as framework from 'vitest'\nimport data from './data.json'\nframework.vi.mock('./x')\n{body}");
    // Nothing but the setup file differs between directories.
    let setup = "import { test, expect } from 'vitest'\nimport './setup.js'\ntest('t', () => { expect(globalThis.mode).toBe('a') })".to_owned();
    // What a dynamic import loads, likewise.
    let dynamic = "import { test, expect } from 'vitest'\ntest('t', async () => { expect(await import('./data.json')).toBeTruthy() })".to_owned();
    let corpora = corpora(
        &[
            ("one/a.test.ts", &plain),
            ("one/b.test.ts", &plain),
            ("one/c.test.ts", &mocked),
            ("two/a.test.ts", &plain),
            ("one/data.json", "{}"),
            ("two/data.json", "{}"),
            ("one/d.test.ts", &setup),
            ("one/e.test.ts", &setup),
            ("two/d.test.ts", &setup),
            ("one/setup.js", "globalThis.mode = 'a'"),
            ("two/setup.js", "globalThis.mode = 'b'"),
            ("one/f.test.ts", &dynamic),
            ("one/g.test.ts", &dynamic),
            ("two/f.test.ts", &dynamic),
            ("one/m.test.ts", &renamed),
            ("one/n.test.ts", &alias),
            ("one/o.test.ts", &namespace),
            ("two/m.test.ts", &elsewhere),
        ],
        MODULE_EFFECT_ENTRIES,
    );
    assert_module_effect_keys(&corpora);
}

/// A file the parser refuses is an error for the caller, not an empty corpus.
#[test]
pub(super) fn refusals_reach_the_caller() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.test.ts");
    let setting = Setting::vitest5(dir.path());
    assert_eq!(
        file(&path, "(((", setting, &mut Run::default()).err(),
        Some(crate::lang::Refusal::Fatal)
    );
}

/// State every test starts from the same value of is not order dependent.
#[test]
pub(super) fn state_every_test_starts_from_the_same_value_of_is_not_order_dependent() {
    let reads = "expect(wrapper).toBeTruthy()";
    let order = Some(Exclusion::OrderDependentState);
    // A before-each reset around the reader, at module level or in its suite.
    assert_eq!(
        reset_reader_exclusion("beforeEach(() => { wrapper = mount() })", reads),
        None
    );
    assert_eq!(
        reset_reader_exclusion(
            "aroundEach(async (run) => { wrapper = mount(); await run() })",
            reads
        ),
        None
    );
    // Not a reset: it runs once, it reads what it replaces, or it is in another suite.
    assert_eq!(
        reset_reader_exclusion("beforeAll(() => { wrapper = mount() })", reads),
        order
    );
    assert_eq!(
        reset_reader_exclusion("beforeEach(() => { wrapper = wrapper || mount() })", reads),
        order
    );
    // A read inside a function the value holds runs later, on the new value.
    assert_eq!(
        reset_reader_exclusion(
            "beforeEach(() => { wrapper = { get: () => wrapper } })",
            reads
        ),
        None
    );
    assert_eq!(
        reset_reader_exclusion(
            "describe('other', () => { beforeEach(() => { wrapper = mount() }) })",
            reads
        ),
        order
    );
    assert_conditional_reset_refusals(reads, order);
}

/// What a file runs while it loads is part of a cross-file key whatever statement holds it: a
/// block or a declaration that calls; a declaration that runs nothing is not.
#[test]
pub(super) fn every_statement_that_runs_while_the_file_loads_is_module_context() {
    let file = |setup: &str| {
        format!(
            "import {{ test, expect, vi }} from 'vitest'\n{setup}\n\
             test('mode', () => {{ expect(process.env.MODE).toBe('a') }})\n"
        )
    };
    let pairs = [
        (
            "if (true) { vi.stubEnv('MODE', 'a') }",
            "if (true) { vi.stubEnv('MODE', 'b') }",
            false,
        ),
        (
            "if (true) { vi.stubEnv('MODE', 'a') }",
            "if (true) { vi.stubEnv('MODE', 'a') }",
            true,
        ),
        (
            "const env = vi.stubEnv('MODE', 'a')",
            "const env = vi.stubEnv('MODE', 'b')",
            false,
        ),
        ("const unused = 1", "const unused = 2", true),
        (
            "export const env = vi.stubEnv('MODE', 'a')",
            "export const env = vi.stubEnv('MODE', 'b')",
            false,
        ),
        ("export const unused = 1", "export const unused = 2", true),
    ];
    for (left, right, equal) in pairs {
        let (left_file, right_file) = (file(left), file(right));
        let corpora = corpora(
            &[("a.test.ts", &left_file), ("b.test.ts", &right_file)],
            &["a.test.ts", "b.test.ts"],
        );
        let key = |index: usize| corpora[index].tests[0].module_key;
        assert_eq!(key(0) == key(1), equal, "{left} / {right}");
    }
}

/// A test or hook callback passed by name runs at test time: what it writes makes readers order
/// dependent, as an inline one does.
#[test]
pub(super) fn a_named_callback_writes_at_run_time() {
    let tests = |writer: &str, registration: &str| {
        by_title(&format!(
            "{HEADER}let count = 0\nlet other = 0\nfunction writer() {{ {writer} }}\n\
             test('first', () => {{ expect(count).toBe(0) }})\n{registration}\n\
             test('second', () => {{ expect(count).toBe(0) }})"
        ))
    };
    for registration in ["test('writer', writer)", "beforeEach(writer)"] {
        let writes = tests("count++", registration);
        assert_eq!(
            writes["second"].exclusion,
            Some(Exclusion::OrderDependentState),
            "{registration}"
        );
        let elsewhere = tests("other++", registration);
        assert_eq!(elsewhere["second"].exclusion, None, "{registration}");
    }
}

/// A function in the title position is the title: the callback comes after it.
#[test]
pub(super) fn a_function_title_is_not_the_callback() {
    let source = format!(
        "{HEADER}const handler = () => {{ expect(1).toBe(1) }}\n\
         test(function title() {{}}, handler)\n\
         test(function title() {{}}, () => {{ expect(1).toBe(1) }})"
    );
    let corpus = corpora(&[("a.test.ts", &source)], &["a.test.ts"]).remove(0);
    let exclusions: Vec<_> = corpus.tests.iter().map(|test| test.exclusion).collect();
    assert_eq!(exclusions, [Some(Exclusion::NamedCallback), None]);
}

/// A callback passed by name is refused however it is bound: reassigned, or shared by two tests.
/// What it writes is still seen, in any argument position, and a named suite body is no suite.
#[test]
pub(super) fn named_callbacks_are_refused_and_their_writes_seen() {
    let tests = by_title(&format!(
        "{HEADER}function body() {{}}\nbody = () => {{ expect(1).toBe(1) }}\n\
         test('reassigned', body)\n\
         let n = 0\nfunction shared() {{ expect(n++).toBe(0) }}\n\
         test('shared a', shared)\ntest('shared b', shared)\n\
         const timeout = 1000\nlet count = 0\nfunction writer() {{ count++ }}\n\
         test('first', () => {{ expect(count).toBe(0) }})\n\
         test('writer', writer, timeout)\n\
         test('second', () => {{ expect(count).toBe(0) }})\n\
         let state = 0\n\
         function suite() {{ beforeEach(() => {{ state = 0 }}); test('inner', () => {{ expect(state).toBe(0) }}) }}\n\
         describe('s', suite)"
    ));
    let exclusion = |title: &str| tests[title].exclusion;
    for title in ["reassigned", "shared a", "shared b", "writer"] {
        assert_eq!(exclusion(title), Some(Exclusion::NamedCallback), "{title}");
    }
    assert_eq!(exclusion("second"), Some(Exclusion::OrderDependentState));
    assert_eq!(
        exclusion("inner"),
        Some(Exclusion::RegisteredInsideFunction)
    );
}

/// A suite's options are part of its tests' keys when they change the outcome.
#[test]
pub(super) fn suite_options_key_their_tests() {
    keys(
        "describe('a', { fails: true }, () => { test('expected to fail', () => { expect(1).toBe(1) }) })\n\
         describe('b', () => { test('plain', () => { expect(1).toBe(1) }) })\n\
         describe('c', { timeout: 10 }, () => { test('timed', () => { expect(1).toBe(1) }) })",
        &[("plain", "timed")],
        &[("expected to fail", "plain")],
    );
}

/// An enclosing suite that is expected to fail inverts its tests' outcome; a whole row that cannot
/// be bound is keyed by its cells as written.
#[test]
pub(super) fn an_expected_failure_suite_and_unbound_rows_key_their_tests() {
    keys(
        "describe.fails('f', () => { test('in fails', () => { expect(1).toBe(1) }) })\n\
         describe('p', () => { test('in plain', () => { expect(1).toBe(1) }) })\n\
         const base = {}\n\
         test.for([{ __proto__: base, n: 1 }, { __proto__: base, n: 2 }, { __proto__: base, n: 1 }])\
         ('proto', ({ n }) => { expect(n).toBe(1) })",
        &[("proto#0", "proto#2")],
        &[("in fails", "in plain"), ("proto#0", "proto#1")],
    );
}
