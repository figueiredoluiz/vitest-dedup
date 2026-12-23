use super::*;

/// A name's value is known only when one declaration binds it and nothing writes it: each way of
/// replacing it reaches the helper reading it, and a type annotation is not a second declaration.
#[test]
fn a_binding_rewritten_any_way_may_register_tests() {
    let files = [
        (
            "cases.ts",
            "import { test } from 'vitest'\nexport function cases() { test('hidden', () => {}) }",
        ),
        (
            "hooks.ts",
            "import { beforeEach } from 'vitest'\nexport const hook = beforeEach",
        ),
    ];
    let header = "import { beforeEach } from 'vitest'; import * as v from 'vitest'\nimport { cases } from './cases'\nimport { hook } from './hooks'\n";
    assert_rewritten_bindings_change_reach(header, &files);
    assert_imported_hook_argument_reach(header, &files);
    assert_erased_declaration_hook_reach(header, &files);
}

fn assert_rewritten_bindings_change_reach(header: &str, files: &[(&str, &str)]) {
    for (closed, open, sites) in [
        (
            "const kept: Function = beforeEach",
            "kept(() => {})",
            ["hook-wrapper@6"].as_slice(),
        ),
        (
            "let moved = beforeEach; moved = cases; const kept = moved",
            "kept(() => {})",
            &["wrapper@5", "wrapper@6"],
        ),
        (
            "const { beforeEach: picked } = v; picked = cases",
            "picked(() => {})",
            &["wrapper@5", "wrapper@6"],
        ),
        (
            "var kept = beforeEach; var { run: kept } = { run: cases }",
            "kept(() => {})",
            &["wrapper@5", "wrapper@6"],
        ),
        (
            "var kept = beforeEach; var [kept] = [cases]",
            "kept(() => {})",
            &["wrapper@5", "wrapper@6"],
        ),
        (
            "const kept = beforeEach; eval('kept')",
            "kept(() => {})",
            &["wrapper@5", "wrapper@6"],
        ),
        (
            "const kept = beforeEach; (eval)('kept')",
            "kept(() => {})",
            &["wrapper@5", "wrapper@6"],
        ),
    ] {
        assert_eq!(
            wrapper_calls(
                &format!("{header}{closed}\nfunction setup() {{ {open} }}\nsetup()"),
                files
            ),
            sites,
            "{closed}"
        );
    }
}

fn assert_erased_declaration_hook_reach(header: &str, files: &[(&str, &str)]) {
    // `declare` gives a name no value, in each of its forms.
    for declared in [
        "declare const g: number",
        "declare function g(): number",
        "declare class g {}",
    ] {
        assert_eq!(
            wrapper_calls(&format!("{header}{declared}\nfunction setup() {{ const n = g; beforeEach(() => {{}}) }}\nsetup()"), files),
            ["wrapper@6"],
            "{declared}"
        );
    }
}

fn assert_imported_hook_argument_reach(header: &str, files: &[(&str, &str)]) {
    // An imported hook keeps the hook's argument rule, inside a helper and at the call.
    let imported = |body: &str| format!("{header}\nfunction setup(n) {{ {body} }}\nsetup(1)");
    assert_eq!(
        wrapper_calls(&imported("hook(() => {}, 1000)"), files)
            .last()
            .map(String::as_str),
        Some("hook-wrapper@6")
    );
    assert_eq!(
        wrapper_calls(&imported("hook(() => {}, n)"), files)
            .last()
            .map(String::as_str),
        Some("wrapper@6")
    );
    assert_eq!(
        wrapper_calls(&format!("{header}const n = 1\nhook(() => {{}}, n)"), files),
        ["wrapper@5"]
    );
    assert_eq!(
        wrapper_calls(&format!("{header}hook`${{cases()}}`"), files),
        ["wrapper@4", "wrapper@4"]
    );
}

/// Every declaration of a binding counts: a `var` naming a parameter or a catch binding is that
/// binding, and it holds what it was handed until the `var` runs. A type sharing a name does not.
#[test]
fn a_var_naming_a_parameter_or_catch_binding_may_register_tests() {
    let files = [(
        "cases.ts",
        "import { test } from 'vitest'\nexport function cases() { test('hidden', () => {}) }",
    )];
    let header = "import { test, beforeEach } from 'vitest'\nimport { cases } from './cases'\n";
    let body = "hook(() => {}); var hook = beforeEach";
    for source in [
        format!("function setup(hook) {{ {body} }}"),
        format!("const setup = function (hook) {{ {body} }}"),
        format!("const setup = (hook) => {{ {body} }}"),
        format!("const o = {{ setup(hook) {{ {body} }} }}"),
        format!("function setup(hook = cases) {{ {body} }}"),
        format!("function setup({{ hook }}) {{ {body} }}"),
        format!("function setup({{ a: [hook] }}) {{ {body} }}"),
        format!("try {{ throw cases }} catch (hook) {{ {body} }}"),
        format!("class K {{ constructor(private hook) {{ {body} }} }}"),
        format!("class K {{ constructor(readonly hook = cases) {{ {body} }} }}"),
    ] {
        assert_eq!(
            wrapper_calls(&format!("{header}{source}"), &files)
                .first()
                .map(String::as_str),
            Some("wrapper@3"),
            "{source}"
        );
    }
    for source in [
        "type t = number; const t = test; t('x', () => {})",
        "const t = test; type t = number; t('x', () => {})",
        "interface t { a: 1 }; const t = test; t('x', () => {})",
        "function other(hook) { return hook }; var hook = beforeEach; hook(() => {})",
        "const other = (hook) => hook; var hook = beforeEach; hook(() => {})",
    ] {
        assert_eq!(
            wrapper_calls(&format!("{header}{source}"), &files),
            Vec::<String>::new(),
            "{source}"
        );
    }
}

/// A namespace alias anything rewrites may hold anything, and so may all that is read from it.
#[test]
fn a_rewritten_namespace_alias_may_register_tests() {
    let files = [(
        "cases.ts",
        "import { test } from 'vitest'\nexport function cases() { test('hidden', () => {}) }",
    )];
    let header = "import * as v from 'vitest'\nimport { cases } from './cases'\n";
    let rewritten = "let api = v; api = { beforeEach: cases }\n";
    for read in [
        "api.beforeEach(() => {})",
        "api.test('x', () => {})",
        "api.describe('s', () => {})",
        "const b = api.beforeEach; b(() => {})",
        "const { beforeEach: b } = api; b(() => {})",
        "const other = api; other.beforeEach(() => {})",
        "(1 ? api.test : api.it)('x', () => {})",
    ] {
        assert_eq!(
            wrapper_calls(&format!("{header}{rewritten}{read}"), &files),
            ["wrapper@4"],
            "{read}"
        );
        assert_eq!(
            wrapper_calls(&format!("{header}const api = v\n{read}"), &files),
            Vec::<String>::new(),
            "{read}"
        );
    }
    assert_eq!(
        wrapper_calls(
            &format!("{header}var api = v; var api = {{ beforeEach: cases }}\napi.beforeEach(() => {{}})"),
            &files
        ),
        ["wrapper@4"]
    );
}
