use super::*;

/// A hook that writes a binding from its previous value makes the tests reading it order-dependent.
#[test]
fn an_accumulating_hook_makes_its_readers_order_dependent() {
    for (hook, expected) in [
        ("count++", true),
        ("count += 1", true),
        ("count = count + 1", true),
        ("count = 1", false),
        ("other = count + 1", false),
    ] {
        let tests = order_dependent(&format!(
            "{ORDER_HEADER}let count = 0\nlet other = 0\n\
             beforeEach(() => {{ {hook} }})\n\
             test('reads', () => {{ expect(count).toBe(1) }})"
        ));
        assert_eq!(tests["reads"], expected, "{hook}");
    }
}

/// A plain hook write reaches a test it does not run right before: another suite's hook, an
/// after-each hook that leaves a new value, a cleanup the hook returns. A write every test starts
/// from the same result of does not.
#[test]
fn a_hook_write_outside_the_tests_own_lifecycle_makes_it_order_dependent() {
    let sibling = "describe('writer', () => { beforeEach(() => { v = 1 }); test('w', () => {}) })";
    for (setup, own, expected) in [
        // Another suite's hook writes the binding; its own binding, or an unrelated one, does not.
        (sibling, "", true),
        (
            "describe('writer', () => { let v = 5; beforeEach(() => { v = 1 }) })",
            "",
            false,
        ),
        (
            "describe('writer', () => { beforeEach(() => { other = 1 }) })",
            "",
            false,
        ),
        // A hook registered by a helper lands wherever the helper is called.
        (
            "function install() { beforeEach(() => { v = 1 }) }\ninstall()",
            "",
            true,
        ),
        // A hook around the reader rewrites it after the writer: before-each always, before-all
        // only when the writer is outside its suite.
        (sibling, "beforeAll(() => { v = 0 })", false),
        (sibling, "beforeEach(() => { ({ v } = { v: 0 }) })", false),
        (
            "",
            "beforeAll(() => { v = 0 })\n\
             describe('writer', () => { beforeEach(() => { v = 1 }) })",
            true,
        ),
        // In the reader's own suite: once per scope, before or after its tests, is the same for
        // each; after each test it must restore the declared value.
        ("", "beforeAll(() => { v = 1 })", false),
        ("", "afterAll(() => { v = 1 })", false),
        ("", "afterEach(() => { v = 1 })", true),
        ("", "afterEach(() => { v = 0 })", false),
        ("", "beforeEach(() => { return () => { v = 1 } })", true),
        // Before each test: a direct write, alone, destructured, in a sequence or a chain.
        ("", "beforeEach(() => { ({ v } = { v: 1 }) })", false),
        ("", "beforeEach(() => { ({ v } = { v: v + 1 }) })", true),
        ("", "beforeEach(() => { ((v = 1), (other = 2)) })", false),
        ("", "beforeEach(() => { other = v = 1 })", false),
        ("", "function set() { v = 1 }\nbeforeEach(set)", false),
        // A write inside a function the hook creates runs when that function is called: not seen.
        ("", "beforeEach(() => { other = () => { v = 1 } })", false),
    ] {
        assert_eq!(
            hook_write_reaches_reader(setup, own),
            expected,
            "{setup} | {own}"
        );
    }
}

#[test]
fn restoration_depends_on_the_first_test_starting_from_the_declared_value() {
    for (setup, own, expected) in [
        // An after-each restore holds only if the first test also starts from the declared value:
        // a once-per-scope hook or module code that sets another value first breaks it, unless a
        // before-each hook rewrites it.
        (
            "",
            "beforeAll(() => { v = 1 })\nafterEach(() => { v = 0 })",
            true,
        ),
        ("v = 1", "afterEach(() => { v = 0 })", true),
        ("", "v = 1\nafterEach(() => { v = 0 })", true),
        // A helper's write runs when something calls it, like a write through a method.
        (
            "function set() { v = 1 }",
            "afterEach(() => { v = 0 })",
            false,
        ),
        (
            "",
            "beforeAll(() => { v = 0 })\nafterEach(() => { v = 0 })",
            false,
        ),
        (
            "",
            "beforeAll(() => { v = 1 })\nbeforeEach(() => { v = 0 })\nafterEach(() => { v = 0 })",
            false,
        ),
    ] {
        assert_eq!(
            hook_write_reaches_reader(setup, own),
            expected,
            "{setup} | {own}"
        );
    }
}

fn hook_write_reaches_reader(setup: &str, own: &str) -> bool {
    order_dependent(&format!(
        "{ORDER_HEADER}import {{ afterEach, afterAll }} from 'vitest'\n\
         let v = 0\nlet other = 0\n\
         {setup}\n\
         describe('scope', () => {{\n{own}\n\
         test('reads', () => {{ expect(v).toBe(0) }}) }})"
    ))["reads"]
}
