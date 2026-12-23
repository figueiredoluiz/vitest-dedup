use super::*;

/// A `const` literal is that literal only while its value fits the text limit, measured in value
/// bytes: an escaped value whose form is longer still fits. Past it the constant is named by its
/// declaration: equal long constants still match each other, but no longer the literal spelled out.
#[test]
fn a_long_const_literal_is_named_by_its_declaration() {
    let fits = "0".repeat(crate::lang::limits::MAX_TEXT_BYTES);
    let long = format!("{fits}0");
    let escaped = r"\x01".repeat(1_000);
    check(
        &format!(
            "{HEADER}const A = '{fits}'\n\
             const B = '{long}'\n\
             const C = '{long}'\n\
             const E = '{escaped}'\n\
             const T = `{long}`\n\
             const U = `{long}`\n\
             test('a', () => {{ expect(A).toBe(1) }})\n\
             test('a-spelled', () => {{ expect('{fits}').toBe(1) }})\n\
             test('b', () => {{ expect(B).toBe(1) }})\n\
             test('c', () => {{ expect(C).toBe(1) }})\n\
             test('b-spelled', () => {{ expect('{long}').toBe(1) }})\n\
             test('e', () => {{ expect(E).toBe(1) }})\n\
             test('e-spelled', () => {{ expect('{escaped}').toBe(1) }})\n\
             test('t', () => {{ expect(T).toBe(1) }})\n\
             test('u', () => {{ expect(U).toBe(1) }})\n\
             test('t-spelled', () => {{ expect(`{long}`).toBe(1) }})"
        ),
        &[],
        &[
            ("a", "a-spelled"),
            ("b", "c"),
            ("e", "e-spelled"),
            ("t", "u"),
        ],
        &[("b", "b-spelled"), ("t", "t-spelled")],
    );
}

/// What a test reads outside itself is named by its declaration, never by its spelling.
#[test]
fn identities_follow_declarations() {
    check(
        &format!(
            "{HEADER}import {{ helper }} from './helper'\n\
             import data from './data.json'\n\
             const N = 1\n\
             const config = {{ a: 1 }}\n\
             const same = {{ a: 1 }}\n\
             const spy = vi.fn()\n\
             const twin = vi.fn()\n\
             let counter = 0\n\
             let other = 0\n\
             function local() {{ return 1 }}\n\
             test('literal', () => {{ expect(N).toBe(1) }})\n\
             test('spelled', () => {{ expect(1).toBe(1) }})\n\
             test('config', () => {{ expect(config).toBeTruthy() }})\n\
             test('same', () => {{ expect(same).toBeTruthy() }})\n\
             test('spy', () => {{ expect(spy).toBeTruthy() }})\n\
             test('twin', () => {{ expect(twin).toBeTruthy() }})\n\
             test('counter', () => {{ expect(counter).toBe(0) }})\n\
             test('other', () => {{ expect(other).toBe(0) }})\n\
             test('imported', () => {{ expect(helper()).toBe(1) }})\n\
             test('local', () => {{ expect(local()).toBe(1) }})\n\
             test('data', () => {{ expect(data).toBeTruthy() }})\n\
             test('param', () => {{ expect(N).toBe(2) }})"
        ),
        &[
            ("helper.ts", "export function helper() { return 1 }"),
            ("data.json", "{}"),
        ],
        &[
            ("literal", "spelled"),
            ("config", "same"),
            ("imported", "local"),
        ],
        &[
            ("spy", "twin"),
            ("counter", "other"),
            ("literal", "param"),
            ("data", "config"),
        ],
    );
}

#[test]
fn unequal_helpers_have_distinct_identities() {
    check(
        &format!(
            "{HEADER}import {{ helper }} from './helper'\n\
             function local() {{ return 1 }}\n\
             test('imported', () => {{ expect(helper()).toBe(1) }})\n\
             test('local', () => {{ expect(local()).toBe(1) }})"
        ),
        &[("helper.ts", "export function helper() { return 2 }")],
        &[],
        &[("imported", "local")],
    );
}

/// A tag reads a template's raw text; an untagged template reads the string it spells.
#[test]
fn a_tagged_template_keeps_its_raw_text() {
    check(
        &format!(
            "{HEADER}test('escaped', () => {{ expect(String.raw`a\\nb`).toBe('x') }})\n\
             test('literal', () => {{ expect(String.raw`a\nb`).toBe('x') }})\n\
             test('escaped sub', () => {{ expect(String.raw`a\\n${{1}}`).toBe('x') }})\n\
             test('literal sub', () => {{ expect(String.raw`a\n${{1}}`).toBe('x') }})\n\
             test('untagged escaped', () => {{ expect(`a\\nb`).toBe('x') }})\n\
             test('untagged literal', () => {{ expect(`a\nb`).toBe('x') }})"
        ),
        &[],
        &[("untagged escaped", "untagged literal")],
        &[("escaped", "literal"), ("escaped sub", "literal sub")],
    );
}

/// Two bindings that each hold an equal object are equal read alone and still two objects read
/// together, in this module or through an import.
#[test]
fn bindings_holding_equal_objects_stay_two_objects() {
    check(
        &format!(
            "{HEADER}import {{ left, right }} from './objects'\n\
             const a = {{}}\n\
             const b = {{}}\n\
             const pattern = /x/\n\
             const twin = /x/\n\
             function f() {{ return 1 }}\n\
             function g() {{ return 1 }}\n\
             test('a', () => {{ expect(a).toBeTruthy() }})\n\
             test('b', () => {{ expect(b).toBeTruthy() }})\n\
             test('a is a', () => {{ expect(a === a).toBe(true) }})\n\
             test('a is b', () => {{ expect(a === b).toBe(true) }})\n\
             test('regex is regex', () => {{ expect(pattern === pattern).toBe(true) }})\n\
             test('regex is twin', () => {{ expect(pattern === twin).toBe(true) }})\n\
             test('f is f', () => {{ expect(f === f).toBe(true) }})\n\
             test('f is g', () => {{ expect(f === g).toBe(true) }})\n\
             test('left is left', () => {{ expect(left === left).toBe(true) }})\n\
             test('left is right', () => {{ expect(left === right).toBe(true) }})"
        ),
        &[(
            "objects.ts",
            "export const left = []\nexport const right = []",
        )],
        &[("a", "b")],
        &[
            ("a is a", "a is b"),
            ("regex is regex", "regex is twin"),
            ("f is f", "f is g"),
            ("left is left", "left is right"),
        ],
    );
}

/// A module-level function or class keeps the name its `.name` reads.
#[test]
fn an_outside_function_keeps_its_name() {
    check(
        &format!(
            "{HEADER}function f() {{}}\n\
             function g() {{}}\n\
             const h = () => {{}}\n\
             const k = () => {{}}\n\
             test('f', () => {{ expect(f.name).toBe('f') }})\n\
             test('g', () => {{ expect(g.name).toBe('f') }})\n\
             test('h', () => {{ expect(h.name).toBe('h') }})\n\
             test('k', () => {{ expect(k.name).toBe('h') }})"
        ),
        &[],
        &[],
        &[("f", "g"), ("h", "k")],
    );
}

/// What runs on a binding while tests register is part of what a test that reads it sees.
#[test]
fn registration_time_uses_are_part_of_an_identity() {
    check(
        &format!(
            "{HEADER}const left = {{}}\n\
             left.mode = 'a'\n\
             const right = {{}}\n\
             right.mode = 'a'\n\
             const third = {{}}\n\
             third.mode = 'b'\n\
             test('left', () => {{ expect(left.mode).toBeTruthy() }})\n\
             test('right', () => {{ expect(right.mode).toBeTruthy() }})\n\
             test('third', () => {{ expect(third.mode).toBeTruthy() }})"
        ),
        &[],
        &[("left", "right")],
        &[("right", "third")],
    );
}

/// A binding assigned while tests register may hold anything by the time a test runs.
#[test]
fn a_binding_written_while_tests_register_equals_only_itself() {
    // Two suites spell the same declaration and the same write: without the guard their bindings
    // read as one identity.
    let suite = |name: &str| {
        format!(
            "describe('{name}', () => {{ let mode = 'a'; mode = 'b'; test('{name}', () => {{ expect(mode).toBeTruthy() }}) }})\n"
        )
    };
    check(
        &format!(
            "{HEADER}import {{ describe }} from 'vitest'\n{}{}",
            suite("one"),
            suite("two")
        ),
        &[],
        &[],
        &[("one", "two")],
    );
}
