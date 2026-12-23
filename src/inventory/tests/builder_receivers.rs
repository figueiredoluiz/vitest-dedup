use super::*;

/// A namespace that exposes the framework's test API under any export name, a NUL-prefixed one
/// included, may replace the fixture builder out of sight: the stored call is not a site.
#[test]
fn a_namespace_exposing_the_api_under_any_name_drops_the_stored_builder_site() {
    for name in ["other", "\\0other"] {
        let main = format!(
            "import {{ test }} from 'vitest'\n\
             import * as ns from './reexport'\n\
             ns['{name}'].extend = () => () => {{}}\n\
             const run = test.extend({{}})\n\
             run('stored', () => {{}})"
        );
        let reexport = format!("export {{ test as '{name}' }} from 'vitest'");
        assert_eq!(
            sites(&main, &[("reexport.ts", &reexport)], false),
            Vec::<String>::new(),
            "{name}"
        );
    }
    // A linked module that exposes no name keeps the site: its NUL-prefixed receiver marker is
    // no exposed name.
    let main = "import { test } from 'vitest'\n\
                import * as ns from './reexport'\n\
                ns['\\0other'].extend = () => () => {}\n\
                const run = test.extend({})\n\
                run('stored', () => {})";
    assert_eq!(
        sites(main, &[("reexport.ts", "export {}")], false),
        ["test@5:1 "]
    );
}

/// A builder bound through either arm of a conditional is a stored builder: an untracked receiver
/// drops every call of it, as it does a plain capture. A logical value is already a wrapper.
#[test]
fn a_builder_bound_through_a_conditional_drops_its_site() {
    let replace = (
        "replace.ts",
        "import { test } from 'vitest'\ntest.extend = () => () => {}",
    );
    let tracked = "import { test } from 'vitest'\nconst run = c ? test.extend({}) : test.extend({})\nrun('stored', () => {})";
    assert_eq!(sites(tracked, &[], false), ["test@3:1 "]);
    let replaced = tracked.replacen("\n", "\nimport './replace'\n", 1);
    assert_eq!(sites(&replaced, &[replace], false), Vec::<String>::new());
}

/// Mocking helpers that load no module keep a plain builder's site; module mocks, loaders, helper
/// results that are the namespace, the framework's API global and calls handed a receiver drop it.
#[test]
fn only_receiver_safe_mocking_calls_keep_a_stored_builder() {
    let files = [
        ("dep.ts", "export const value = 1"),
        (
            "replace.ts",
            "import { test } from 'vitest'\ntest.extend = () => () => {}",
        ),
        ("index.ts", "__vitest_index__.test.extend = () => () => {}"),
    ];
    let builder = "const run = test.extend({})\nrun('stored', () => {})";
    let case = |line: &str| {
        let source = format!("import {{ test, vi }} from 'vitest'\n{line}\n{builder}");
        sites(&source, &files, false)
    };
    for kept in [
        "const spy = vi.fn()",
        "vi.spyOn(console, 'log')",
        "vi.useFakeTimers(); vi.useRealTimers()",
        "const hoisted = vi.hoisted(() => 1)",
        "vi.stubEnv('MODE', 'test')",
        "vi['fn']()",
        "import './dep'",
        "globalThis.fetch = vi.fn()",
        "const now = vi.getRealSystemTime()",
        "const call = (cb: Function): typeof __vitest_index__ => cb()",
    ] {
        assert_eq!(case(kept), ["test@4:1 "], "{kept}");
    }
    assert_unsafe_mocking_drops_builder(case);
}

fn assert_unsafe_mocking_drops_builder(case: impl Fn(&str) -> Vec<String>) {
    for dropped in [
        "vi.mock('./dep')",
        "vi.mock('./dep', () => ({ value: 2 }))",
        "vi.doMock('./dep')",
        "vi.mock('vitest')",
        "await vi.importActual('./replace')",
        "await vi.importMock('./dep')",
        "vi.spyOn(test, 'extend')",
        "vi.fn(test)",
        "vi[name]()",
        "const fn = vi.fn",
        "helper(vi)",
        "void __vitest_index__",
        "void globalThis.__vitest_index__",
        "import './index'",
        "await vi.useRealTimers().importActual('./replace')",
        "const timers = vi.useFakeTimers()",
        "Reflect.get(globalThis, '__vitest_index__').test.extend = () => () => {}",
        "globalThis['__vitest_index__'].test.extend = () => () => {}",
        "const global = globalThis",
        "const key = 'k'\nglobalThis.globalThis[key].test.extend = () => () => {}",
    ] {
        assert_eq!(case(dropped), Vec::<String>::new(), "{dropped}");
    }
}

/// A demoted builder escapes at each runtime read, not where a type names it.
#[test]
fn a_demoted_builder_escapes_only_at_runtime_reads() {
    let files = [(
        "replace.ts",
        "import { test } from 'vitest'\ntest.extend = () => () => {}",
    )];
    let escapes = |line: &str| {
        let main = format!("import {{ test }} from 'vitest'\nimport './replace'\nconst run = test.extend({{}})\n{line}");
        inventory_of(&main, &files, false).0.escapes.len()
    };
    assert_eq!(escapes("type Run = typeof run"), 0);
    assert_eq!(escapes("let other: typeof run.name"), 0);
    assert_eq!(escapes("void run"), 1);
}

/// Repeated links to one module share its export summary instead of retaining a copy each.
#[test]
fn repeated_links_share_one_export_summary() {
    let files = [
        ("dep.ts", "export const a = 1\nexport const b = 2"),
        ("other.ts", "export const c = 3"),
    ];
    let summaries = |main: &str| {
        super::super::module::take_linked_summaries();
        inventory_of(main, &files, false);
        super::super::module::take_linked_summaries()
    };
    let repeated =
        "import './dep'\n".repeat(3) + "export * from './dep'\nexport { a } from './dep'";
    assert_eq!(summaries(&repeated), 1);
    assert_eq!(summaries(&(repeated + "\nimport './other'")), 2);
    // Spellings of one resolved module share it too.
    assert_eq!(summaries("import './dep'\nimport '././dep'"), 1);
}

/// A loaded module's opaque sequence builder called on load still registers, so a namespace barrel
/// forwards the load; a call deferred into a function forwards none.
#[test]
fn an_opaque_sequence_builder_called_on_load_is_an_eager_load() {
    for (call, loads) in [
        ("run('eager', () => {})", 1),
        ("export const later = () => run('deferred', () => {})", 0),
    ] {
        let producer = format!(
            "import {{ test }} from 'vitest'\nvoid [test]\n\
             export const run = (0, test.extend({{}}))\n{call}"
        );
        let files = [
            ("producer.ts", producer.as_str()),
            ("barrel.ts", "export * as helper from './producer'"),
        ];
        let (found, _) = inventory_of("import './barrel'", &files, false);
        assert_eq!(found.loads.len(), loads, "{call}");
    }
}

/// A type query names the framework API without reading it at runtime, so it leaves a stored
/// builder's receiver proof intact; a value read hands the receiver out.
#[test]
fn a_type_query_of_the_api_keeps_a_stored_builder() {
    let case = |line: &str| {
        let main = format!(
            "import {{ test, vi }} from 'vitest'\n{line}\n\
             const run = test.extend({{}})\nrun('stored', () => {{}})"
        );
        sites(&main, &[], false)
    };
    for kept in [
        "type Api = typeof test",
        "type Mock = typeof vi",
        "let spy: typeof vi.fn",
    ] {
        assert_eq!(case(kept), ["test@4:1 "], "{kept}");
    }
    assert_eq!(case("helper(test)"), Vec::<String>::new());
    assert_eq!(case("helper(vi)"), Vec::<String>::new());
}

/// A demoted builder read only while a test callback runs registers nothing Vitest collects; a
/// read at collection time still escapes.
#[test]
fn a_demoted_builder_called_inside_a_test_callback_is_no_escape() {
    let files = [(
        "replace.ts",
        "import { test } from 'vitest'\ntest.extend = () => () => {}",
    )];
    let escapes = |line: &str| {
        let main = format!(
            "import {{ test }} from 'vitest'\nimport './replace'\n\
             const run = test.extend({{}})\n{line}"
        );
        inventory_of(&main, &files, false).0.escapes.len()
    };
    assert_eq!(
        escapes("test('outer', () => { run('inner', () => {}) })"),
        0
    );
    assert_eq!(
        escapes("const later = () => run('inner', () => {})\ntest('outer', () => later())"),
        0
    );
    assert_eq!(
        escapes("run('stored', () => {})\ntest('outer', () => {})"),
        1
    );
    // A member such as `concurrent` may itself be replaced to run its callback during collection.
    assert_eq!(
        escapes("test.concurrent('outer', () => { run('inner', () => {}) })"),
        1
    );
    assert_eq!(
        escapes(
            "const register = test.concurrent\nregister('outer', () => { run('inner', () => {}) })"
        ),
        1
    );
}
