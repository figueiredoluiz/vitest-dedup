use super::*;

/// An after-each hook that sets a binding declared without a value back to `undefined` restores
/// it; a shadowed `undefined` is not the value.
#[test]
fn an_after_each_hook_restoring_undefined_is_not_order_dependent() {
    let case = |restore: &str| {
        order_dependent(&format!(
            "{ORDER_HEADER}import {{ afterEach }} from 'vitest'\n\
             describe('scope', () => {{\n\
             let v\n\
             afterEach(() => {{ {restore} }})\n\
             test('reads', () => {{ expect(v).toBeUndefined() }}) }})"
        ))["reads"]
    };
    assert!(!case("v = undefined"));
    assert!(case("v = 1"));
    assert!(case("const undefined = 1; v = undefined"));
}

/// An after-each hook restores a primitive initializer spelled alike: the global `undefined`, or a
/// sign, negation or `void` of a primitive literal.
#[test]
fn an_after_each_hook_restoring_a_primitive_initializer_is_not_order_dependent() {
    let case = |init: &str, restore: &str| {
        order_dependent(&format!(
            "{ORDER_HEADER}import {{ afterEach }} from 'vitest'\n\
             describe('scope', () => {{\n\
             let v = {init}\n\
             afterEach(() => {{ {restore} }})\n\
             test('reads', () => {{ expect(v).toBe({init}) }}) }})"
        ))["reads"]
    };
    for same in ["undefined", "-1", "+1", "!0", "void 0"] {
        assert!(!case(same, &format!("v = {same}")), "{same}");
    }
    assert!(case("-1", "v = 1"));
    assert!(case("-1", "v = +1"));
    assert!(case("-1", "v = -2"));
    assert!(case("-/a/", "v = -/a/"));
    assert!(case("-x", "v = -x"));
    assert!(case("undefined", "v = null"));
    assert!(case("undefined", "const undefined = 1; v = undefined"));
}

/// A hook write restores the declared value only when it spells the same inert literal; a cleanup
/// a hook returns runs after its tests, and a write the analysis cannot read as `v = value` varies.
#[test]
fn hook_writes_restore_only_the_declared_inert_value() {
    assert!(!hook_changes_inert_value(
        "afterEach(() => { v = [1, { a: 'x' }] })"
    ));
    for differs in [
        "v = [1, { a: 'y' }]",
        "v = [1]",
        "v = { a: 'x' }",
        "v = [1, { [a]: 'x' }]",
        "v = [1, { a: f() }]",
        "[v] = [[1, { a: 'x' }]]",
    ] {
        assert!(
            hook_changes_inert_value(&format!("afterEach(() => {{ {differs} }})")),
            "{differs}"
        );
    }
    // A before-all cleanup runs once after the scope's tests; a before-each one after each test.
    assert!(!hook_changes_inert_value(
        "beforeAll(() => () => { v = 2 })"
    ));
    assert!(hook_changes_inert_value(
        "beforeEach(() => () => { v = 2 })"
    ));
    // Vitest ignores what an after or around hook returns: that function never runs.
    assert!(!hook_changes_inert_value(
        "afterEach(() => () => { v = 2 })"
    ));
    assert!(!hook_changes_inert_value("afterAll(() => () => { v = 2 })"));
    assert!(!hook_changes_inert_value(
        "aroundEach(async (run) => { await run(); return () => { v = 2 } })"
    ));
    // A cleanup is read on its own: one restoring the declared value leaves every test alike.
    assert!(!hook_changes_inert_value(
        "beforeEach(() => () => { v = [1, { a: 'x' }] })"
    ));
    // A default in the pattern runs only when the value is missing.
    assert!(hook_changes_inert_value(
        "beforeEach(() => { [v = 1] = [] })"
    ));
}

#[test]
fn before_each_hooks_can_shield_readers_from_lifecycle_writes() {
    // A before-each hook around the test rewrites what an after-each one left; a before-all
    // one runs once, so it does not.
    let shielded =
        |shield: &str, writer: &str| hook_changes_inert_value(&format!("{shield}\n{writer}"));
    assert!(!shielded(
        "beforeEach(() => { [v] = [[1]] })",
        "afterEach(() => { v = 2 })"
    ));
    assert!(!shielded(
        "beforeEach(() => { v = [1] })",
        "beforeEach(() => () => { v = 2 })"
    ));
    assert!(shielded(
        "beforeAll(() => { v = [1] })",
        "afterEach(() => { v = 2 })"
    ));
    assert!(shielded(
        "beforeEach(() => { v = v.concat(1) })",
        "afterEach(() => { v = 2 })"
    ));
}

fn hook_changes_inert_value(hook: &str) -> bool {
    order_dependent(&format!(
        "{ORDER_HEADER}import {{ afterEach, afterAll }} from 'vitest'\n\
         describe('scope', () => {{\n\
         let v = [1, {{ a: 'x' }}]\n\
         {hook}\n\
         test('reads', () => {{ expect(v).toEqual([1, {{ a: 'x' }}]) }}) }})"
    ))["reads"]
}

/// A binding every test starts from the same value of is not order-dependent: one the test assigns
/// first, or one a before-each hook around it surely assigns.
#[test]
fn state_every_test_starts_from_the_same_value_of_is_not_order_dependent() {
    let reads = "expect(wrapper).toBeTruthy()";
    // A before-each reset around the reader, at module level or in its suite.
    assert!(!reader_depends_on_wrapper(
        "beforeEach(() => { wrapper = mount() })",
        reads
    ));
    assert!(!reader_depends_on_wrapper(
        "aroundEach(async (run) => { wrapper = mount(); await run() })",
        reads
    ));
    // Not a reset: it runs once, it reads what it replaces, or it is in another suite.
    assert!(reader_depends_on_wrapper(
        "beforeAll(() => { wrapper = mount() })",
        reads
    ));
    assert!(reader_depends_on_wrapper(
        "beforeEach(() => { wrapper = wrapper || mount() })",
        reads
    ));
    // A read inside a function the value holds runs later, on the new value.
    assert!(!reader_depends_on_wrapper(
        "beforeEach(() => { wrapper = { get: () => wrapper } })",
        reads
    ));
    assert!(reader_depends_on_wrapper(
        "describe('other', () => { beforeEach(() => { wrapper = mount() }) })",
        reads
    ));
    // Nor one that may not run: under a condition, or after a way out of the hook.
    assert!(reader_depends_on_wrapper(
        "beforeEach(() => { if (ready) wrapper = mount() })",
        reads
    ));
    assert!(reader_depends_on_wrapper(
        "beforeEach(() => { if (ready) return; wrapper = mount() })",
        reads
    ));
    // Nor one a helper registers for whichever suite calls it.
    assert!(reader_depends_on_wrapper(
        "function setup() { beforeEach(() => { wrapper = mount() }) }",
        reads
    ));
    // Nor one registered under a condition.
    assert!(reader_depends_on_wrapper(
        "if (ready) beforeEach(() => { wrapper = mount() })",
        reads
    ));
    // A concise hook body runs whenever the hook does.
    assert!(!reader_depends_on_wrapper(
        "beforeEach(() => (wrapper = mount()))",
        reads
    ));
}

#[test]
fn a_read_depends_on_whether_the_tests_own_assignment_runs_first() {
    // The reader's own assignment first, directly in its body.
    assert!(!reader_depends_on_wrapper(
        "",
        "wrapper = mount(); expect(wrapper).toBeTruthy()"
    ));
    assert!(reader_depends_on_wrapper(
        "",
        "expect(wrapper).toBeNull(); wrapper = mount()"
    ));
    assert!(reader_depends_on_wrapper(
        "",
        "if (flag) wrapper = mount(); expect(wrapper).toBeTruthy()"
    ));
    // Only the writer reads its own write.
    let tests = order_dependent(&format!(
        "{ORDER_HEADER}let shared = 0\n\
         test('writer', () => {{ shared = 1; expect(1).toBe(1) }})\n\
         test('reader', () => {{ expect(shared).toBe(0) }})"
    ));
    assert!(!tests["writer"] && tests["reader"]);
}

fn reader_depends_on_wrapper(setup: &str, reader: &str) -> bool {
    order_dependent(&format!(
        "{ORDER_HEADER}let wrapper = null\n\
         {setup}\n\
         test('writer', () => {{ wrapper = mount(); expect(wrapper).toBeTruthy() }})\n\
         describe('readers', () => {{ test('reader', () => {{ {reader} }}) }})"
    ))["reader"]
}
