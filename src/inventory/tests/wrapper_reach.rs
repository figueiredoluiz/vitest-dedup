use super::*;

/// A hook read as a global is the API until the module writes that global, under any spelling of
/// its key; a key only known when it runs may be that global.
#[test]
fn a_global_the_module_writes_may_register_tests() {
    let calls = |source: &str| -> Vec<String> {
        sites(source, &[], true)
            .into_iter()
            .filter(|site| site.contains("wrapper@"))
            .map(|site| site.split(':').next().unwrap().to_owned())
            .collect()
    };
    let call = "function setup() { beforeEach(() => {}) }\nsetup()";
    assert_eq!(calls(call), ["hook-wrapper@2"]);
    for write in [
        "globalThis.beforeEach = () => {}",
        "global.beforeEach = () => {}",
        "globalThis['beforeEach'] = () => {}",
        "globalThis[process.argv[2]] = () => {}",
        "({ beforeEach: globalThis.beforeEach } = { beforeEach() {} })",
        "[globalThis.beforeEach] = [() => {}]",
        "for (globalThis.beforeEach of [() => {}]) {}",
        "globalThis.beforeEach++",
        "(globalThis).beforeEach = () => {}",
        "(globalThis.beforeEach) = () => {}",
        "window.beforeEach = () => {}",
        "self.beforeEach = () => {}",
    ] {
        assert_eq!(
            calls(&format!("{write}\n{call}")),
            ["wrapper@2", "wrapper@3"],
            "{write}"
        );
    }
    for unrelated in [
        "globalThis.other = 1",
        "globalThis['other'] = 1",
        "globalThis['*'] = 1",
        "const local = {}; local.beforeEach = 1",
        "const globalThis = {}; globalThis.beforeEach = 1",
    ] {
        assert_eq!(
            calls(&format!("{unrelated}\n{call}")),
            ["hook-wrapper@3"],
            "{unrelated}"
        );
    }
}

/// Reach is a fixpoint over recursion: two hooks-only wrappers calling each other stay hooks-only,
/// and a test in either widens both, whichever is declared first.
#[test]
fn recursive_wrappers_take_the_widest_reach_of_their_cycle() {
    let header = "import { test, beforeEach } from 'vitest'\n";
    let pair = |extra: &str| {
        format!(
            "{header}function a(n) {{ beforeEach(() => {{}}); if (n) b(0) }}\n\
             function b(n) {{ beforeEach(() => {{}}); {extra}if (n) a(0) }}\n\
             a(2)\nb(2)"
        )
    };
    assert_eq!(
        wrapper_calls(&pair(""), &[]),
        [
            "hook-wrapper@2",
            "hook-wrapper@3",
            "hook-wrapper@4",
            "hook-wrapper@5"
        ]
    );
    assert_eq!(
        wrapper_calls(&pair("test('t', () => {}); "), &[]),
        ["wrapper@2", "wrapper@3", "wrapper@4", "wrapper@5"]
    );
}

/// An alias of a wrapper, and a value a call handed a registration function returns, follow the
/// wrapper's final reach: an alias taken before the wrapper widened is widened with it.
#[test]
fn an_alias_follows_its_wrapper_and_a_derived_value_may_register_tests() {
    let header = "import { it, test, beforeEach } from 'vitest'\n";
    let calls = wrapper_calls(
        &format!(
            "{header}const early = setup\n\
             function setup() {{ beforeEach(() => {{}}); helper() }}\n\
             function helper() {{ test('t', () => {{}}) }}\n\
             early()"
        ),
        &[],
    );
    assert_eq!(calls.last().map(String::as_str), Some("wrapper@5"));
    let derived = wrapper_calls(
        &format!("{header}const filterable = (t) => t\nfilterable(it)('x', () => {{}})"),
        &[],
    );
    assert_eq!(derived, ["wrapper@3"]);
}
