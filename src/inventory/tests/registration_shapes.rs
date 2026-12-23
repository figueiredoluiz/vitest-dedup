use super::*;

#[test]
fn every_way_to_reach_the_api_is_a_site() {
    let found = sites(
        "import { test, describe, beforeEach, bench } from 'vitest'\n\
         import * as v from 'vitest'\n\
         const { it } = import.meta.vitest\n\
         const t = test\n\
         const my = test.extend({ a: 1 })\n\
         describe('s', () => {\n\
           beforeEach(() => {})\n\
           v.it('a', () => {})\n\
           it('b', () => {})\n\
           t.skip('c', () => {})\n\
           my('d', () => {})\n\
           test.each([[1], [2]])('e %s', (n) => {})\n\
           bench('f', () => {})\n\
         })",
        &[],
        false,
    );
    assert_eq!(
        found,
        [
            "suite@6:1 ",
            "BeforeEach@7:1 ",
            "test@8:3 it",
            "test@9:1 ",
            "test@10:3 skip",
            // No `my` site: destructuring `import.meta.vitest` reads the receiver untracked, so
            // each read of the stored builder is an escape instead.
            "test@12:22 each.()",
            "bench@13:1 ",
        ]
    );
}

/// A conditional callee is a site, but it reads the receiver untracked, so a stored fixture
/// builder in the same file is no longer a registration value: its call is not a site.
#[test]
fn an_untracked_receiver_read_drops_the_stored_builder_site() {
    let source = |callee: &str| {
        format!(
            "import {{ test }} from 'vitest'\n\
             const my = test.extend({{ a: 1 }})\n\
             my('d', () => {{}})\n\
             {callee}('g', () => {{}})"
        )
    };
    assert_eq!(
        sites(&source("test.only"), &[], false),
        ["test@3:1 ", "test@4:6 only"]
    );
    assert_eq!(
        sites(&source(";(only ? test.only : test)"), &[], false),
        ["test@4:3 "]
    );
}

#[test]
fn a_free_name_is_the_api_only_under_globals() {
    let main = "describe('s', () => { it('a', () => {}); afterAll(() => {}) })";
    assert!(sites(main, &[], false).is_empty());
    assert_eq!(
        sites(main, &[], true),
        [
            "suite@1:1  global",
            "test@1:23  global",
            "AfterAll@1:42  global"
        ]
    );
    // A declared name shadows the global.
    assert!(sites("const it = (a, b) => {}\nit('a', () => {})", &[], true).is_empty());
}

/// Nothing inside a test, row or hook callback is a site: Vitest collects the file before those
/// callbacks run and refuses or ignores a registration made while they do. A suite callback runs
/// at collection, so what it holds stays a site.
#[test]
fn registrations_inside_runtime_callbacks_are_not_sites() {
    let helper = (
        "u.ts",
        "import { beforeAll } from 'vitest'\n\
         export function setup() { beforeAll(() => {}); return { value: () => 1 } }",
    );
    let found = |main: &str| sites(main, &[helper], false);
    let header = "import { describe, test, beforeAll, beforeEach, afterEach } from 'vitest'\n\
                  import { setup } from './u'\n";
    for body in [
        "test('t', () => { test('x', () => {}); beforeEach(() => {}); setup().value() })",
        "beforeAll(() => { test('x', () => {}) })",
        "beforeEach(() => { afterEach(() => {}) })",
        "test.each([1])('r %i', () => { test('x', () => {}) })",
    ] {
        assert_eq!(found(&format!("{header}{body}")).len(), 1, "{body}");
    }
    let suite = found(&format!(
        "{header}describe('s', () => {{ const {{ value }} = setup(); value(); test('a', () => {{}}) }})"
    ));
    assert_eq!(suite.len(), 4, "{suite:?}");

    assert_runtime_callback_local_calls(found, header);
    // A recursive reference is not an external call. If nobody calls the function, its sites
    // remain visible as the proof of what calling it could register.
    let recursive = found(&format!(
        "{header}describe('s', () => {{ const {{ value }} = setup(); \
         function unused() {{ unused(); return value() }}; test('a', () => {{}}) }})"
    ));
    assert_eq!(recursive.len(), 5, "{recursive:?}");
}

fn assert_runtime_callback_local_calls(found: impl Fn(&str) -> Vec<String>, header: &str) {
    // A local function runs only at runtime when every call of it does; then its calls are not
    // sites either. Calling it in the suite body, keeping it as a value, reassigning or exporting
    // it, or never calling it keeps its sites.
    let locals = |declare: &str, use_it: &str| {
        found(&format!(
            "{header}describe('s', () => {{ const {{ value }} = setup(); {declare}; {use_it} \
             test('a', () => {{ check() }}) }})"
        ))
        .len()
    };
    let check = "function check() { return value() }";
    assert_eq!(locals(check, ""), 3);
    assert_eq!(locals("const check = () => value()", ""), 3);
    assert_eq!(
        locals(
            "function inner() { return value() }; function check() { return inner() }",
            ""
        ),
        3
    );
    assert_eq!(locals(check, "check();"), 5);
    assert_eq!(locals(check, "const kept = [check];"), 4);
    assert_eq!(locals("let check = () => value(); check = () => 1", ""), 4);
    // A direct `eval` may read or rebind the local without a recorded reference.
    assert_eq!(locals(check, "eval('');"), 4);
    // A removal propagates down a chain: one call from the suite body keeps every link's sites.
    let chain = "function inner() { return value() }; function mid() { return inner() }; \
                 function check() { return mid() }";
    assert_eq!(locals(chain, ""), 3);
    assert!(locals(chain, "check();") > 3);
}

/// Removing a collection-time caller must flow through its callees without rescanning every
/// candidate. The former fixpoint loop took quadratic time for this callee-first chain.
#[test]
fn collection_time_helper_chains_are_bounded() {
    let mut main = String::from(
        "import { test } from 'vitest'\n\
         function f0() { return 1 }\n",
    );
    for level in 1..2_000 {
        main.push_str(&format!(
            "function f{level}() {{ return f{}() }}\n",
            level - 1
        ));
    }
    main.push_str(
        "f1999();\n\
         test('a', () => {});\n\
         test('b', () => {});\n",
    );
    let started = std::time::Instant::now();
    assert_eq!(sites(&main, &[], false).len(), 2);
    assert!(started.elapsed() < std::time::Duration::from_secs(2));
}

/// A test function carries the suite and hook registrations as members (`test.describe`,
/// `test.beforeEach`): each is the top-level function, so nothing chained before it applies. A
/// call before the member ran code the registration does not record, so that site is a wrapper;
/// a table's call returns a function that carries none.
#[test]
fn a_test_function_member_registers_what_the_top_level_name_does() {
    let main = "import { test, it } from 'vitest'\n\
         test.beforeEach(() => {})\n\
         it.skip.afterAll(() => {})\n\
         test.extend({ a: 1 }).aroundEach(async (run) => { await run() })\n\
         test.only.describe.skip('s', () => {})\n\
         test.skipIf(true).suite('t', () => {})\n\
         const group = test.describe\n\
         group('u', () => {})\n\
         test.each([[1]]).describe('v', () => {})\n\
         test.skip('w', () => {})\n\
         ;(globalThis.flag ? test : it).describe('x', () => {})";
    assert_eq!(
        sites(main, &[], false),
        [
            "BeforeEach@2:6 ",
            "AfterAll@3:9 ",
            "wrapper@4:23 extend.().aroundEach via-wrapper",
            "suite@5:20 skip",
            "wrapper@6:19 skipIf.().suite via-wrapper",
            "suite@8:1 ",
            "test@9:18 each.().describe",
            "test@10:6 skip",
            "wrapper@11:32 describe via-wrapper",
        ]
    );
    let (found, _) = inventory_of(main, &[], false);
    let members: Vec<bool> = found
        .sites
        .iter()
        .map(|site| site.member.is_some())
        .collect();
    assert_eq!(
        members,
        [true, true, false, true, false, false, false, false, false]
    );
}

/// Vitest calls a suite factory with its `test` API, so a call through a suite callback's parameter
/// is a wrapper call; a table's callback receives a row, so its parameters are ordinary values.
#[test]
fn a_suite_callback_parameter_is_a_wrapper() {
    let wrappers = |main: &str| {
        sites(main, &[], false)
            .iter()
            .filter(|site| site.starts_with("wrapper@"))
            .count()
    };
    for (main, expected) in [
        (
            "import { describe } from 'vitest'\n\
             describe('s', (test) => { test('a', () => {}); test.skip('b', () => {}) })",
            2,
        ),
        (
            "import { describe } from 'vitest'\n\
             describe('s', { timeout: 1 }, function ({ skip }) { skip('a', () => {}) })",
            1,
        ),
        (
            "import { describe } from 'vitest'\n\
             describe.concurrent('s', (t) => { const u = t; u('a', () => {}) })",
            1,
        ),
        (
            "import { describe, test } from 'vitest'\n\
             describe('s', (api) => { test('a', () => {}) })",
            0,
        ),
        (
            "import { describe } from 'vitest'\n\
             describe.each([[() => 1]])('s %s', (make) => { make() })",
            0,
        ),
        (
            "import { describe } from 'vitest'\n\
             describe.for([[() => 1]])('s %s', ([make]) => { make() })",
            0,
        ),
    ] {
        assert_eq!(wrappers(main), expected, "{main}");
    }
}

/// Names that only look like the API (a member `foo.test`, an `it` from another package) and
/// builder or table calls that are never invoked register nothing.
#[test]
fn lookalikes_and_fixture_builders_register_nothing() {
    let found = sites(
        "import { test } from 'vitest'\n\
         import { it } from 'other'\n\
         foo.test('a', () => {})\n\
         it('b', () => {})\n\
         test.extend({ a: 1 })\n\
         test.scoped({ a: 2 })\n\
         test.each([[1]])\n\
         vi.fn()",
        &[],
        false,
    );
    assert!(found.is_empty(), "{found:?}");
}
