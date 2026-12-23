use super::*;

/// A wrapper whose body registers only hooks may register only hooks; one test in it, a call of a
/// wrapper that registers tests, or a registration function read as a value widens it.
#[test]
fn a_wrapper_registers_hooks_only_until_its_body_may_register_a_test() {
    let header = "import { test, beforeEach, afterEach, describe } from 'vitest'\n";
    let hooks = "function setup() { beforeEach(() => {}); afterEach(() => {}) }\n";
    assert_eq!(
        wrapper_calls(
            &format!("{header}{hooks}setup()\ndescribe('s', () => {{ setup() }})"),
            &[]
        ),
        ["hook-wrapper@3", "hook-wrapper@4"]
    );
    let widened = [
        "function setup() { beforeEach(() => {}); test('t', () => {}) }\n",
        "function tests() { test('t', () => {}) }\nfunction setup() { beforeEach(() => {}); tests() }\n",
        "function setup() { beforeEach(() => {}); [test].forEach((declare) => declare('t', () => {})) }\n",
    ];
    for body in widened {
        let calls = wrapper_calls(&format!("{header}{body}setup()"), &[]);
        assert_eq!(
            calls.last().unwrap().split('@').next(),
            Some("wrapper"),
            "{body}"
        );
    }
}

/// Only an unused plain result can discard the return value of a proved hook registration.
#[test]
fn hook_initializer_results_cannot_supply_an_unknown_registration_value() {
    let header = "import {beforeEach} from 'vitest';\n";
    for declaration in [
        "const stop = beforeEach(() => {})",
        "let stop = beforeEach(() => {})",
        "var stop = beforeEach(() => {})",
    ] {
        assert_eq!(
            wrapper_calls(
                &format!("{header}function setup(){{{declaration}}}\nsetup()"),
                &[]
            ),
            ["hook-wrapper@3"],
            "{declaration}"
        );
    }
    for declaration in [
        "const stop = beforeEach(() => {}); return stop",
        "const stop = beforeEach(() => {}); stop()",
        "const {stop} = beforeEach(() => {})",
        "const stop = beforeEach(unknown)",
        "const stop = unknown(); beforeEach(() => {})",
        "using stop = beforeEach(() => {})",
    ] {
        assert_eq!(
            wrapper_calls(
                &format!("{header}function setup(){{{declaration}}}\nsetup()"),
                &[]
            ),
            ["wrapper@3"],
            "{declaration}"
        );
    }
}

/// A wrapper is hooks-only only when its body runs nothing else: each other call, read, operator,
/// spread or default may run project code that registers a test the analysis does not see.
#[test]
fn a_hooks_only_wrapper_runs_nothing_but_hooks() {
    let files = [
        (
            "cases.ts",
            "import { test } from 'vitest'\nexport function cases() { test('hidden', () => {}) }",
        ),
        (
            "hooks.ts",
            "import { beforeEach } from 'vitest'\nexport default function () { beforeEach(() => {}) }",
        ),
        (
            "open.ts",
            "import { beforeEach } from 'vitest'\nexport default (run) => { beforeEach(() => {}); run() }",
        ),
    ];
    assert_eq!(
        wrapper_calls(
            "import hooks from './hooks'\nimport open from './open'\nhooks()\nopen(() => {})",
            &files
        ),
        ["hook-wrapper@3", "wrapper@4"]
    );
    let header = "import { beforeEach, afterEach, test } from 'vitest'; import * as v from 'vitest'\nimport * as helpers from './cases'\n\
                  const local = { cases() { test('hidden', () => {}) }, get read() { test('hidden', () => {}); return 0 } }\n";
    let closed = "function setup(timeout) { let n = 0; const state = { n, list: [n, 'a'], at: `t` }; \
                  if (timeout) { beforeEach(() => {}, 1000) } else afterEach(() => {}); return state }\nsetup()";
    assert_eq!(
        wrapper_calls(&format!("{header}{closed}"), &files),
        ["hook-wrapper@5"]
    );
    let async_closed =
        "async function setup() { const unset = undefined; v.beforeEach(() => {}); return }\nsetup()";
    assert_eq!(
        wrapper_calls(&format!("{header}{async_closed}"), &files),
        ["hook-wrapper@5"]
    );
    assert_open_hook_wrappers(header, &files);
    assert_hook_wrapper_with_imported_effects(header, &files);
}

fn assert_hook_wrapper_with_imported_effects(header: &str, files: &[(&str, &str)]) {
    for open in [
        "function setup() { beforeEach(() => {}); helpers.cases() }",
        "function setup(n = helpers.cases()) { beforeEach(() => {}) }",
        "function setup() { (helpers.cases() ? beforeEach : beforeEach)(() => {}) }",
    ] {
        assert_eq!(
            wrapper_calls(&format!("{header}{open}\nsetup()"), files),
            ["wrapper@4", "wrapper@5"],
            "{open}"
        );
    }
    let rewritten = "let api = v; api = { beforeEach: helpers.cases }; function setup() { api.beforeEach(() => {}) }\nsetup()";
    assert_eq!(
        wrapper_calls(&format!("{header}{rewritten}"), files),
        ["wrapper@4", "wrapper@5"]
    );
}

fn assert_open_hook_wrappers(header: &str, files: &[(&str, &str)]) {
    for open in [
        "function setup() { beforeEach(() => {}); local.cases() }",
        "function setup(run) { beforeEach(() => {}); run() }",
        "function setup({ n }) { beforeEach(() => {}) }",
        "function setup() { beforeEach(() => {}); local.read }",
        "function setup() { const n = local.read; beforeEach(() => {}) }",
        "function setup() { beforeEach(() => {}, local.read) }",
        "function setup() { beforeEach(...[() => {}]) }",
        "function setup(n) { if (n + 1) beforeEach(() => {}) }",
        "function setup() { beforeEach(() => {}); return `${local.read}` }",
        "function setup() { beforeEach(() => {}); for (const n of [0]) {} }",
        "let setup = () => { beforeEach(() => {}) }; setup = helpers.cases",
        "function hooks() { beforeEach(() => {}) }; let setup = hooks; setup = helpers.cases",
        "async function setup() { beforeEach(() => {}); return local }",
        "const setup = async (n) => beforeEach(() => {}, n)",
        "function setup() { const config = globalConfig; beforeEach(() => {}, config) }",
        "function setup(timeout) { beforeEach(() => {}, timeout) }",
        "var setup = function () { beforeEach(() => {}) }; var setup = helpers.cases",
    ] {
        assert_eq!(
            wrapper_calls(&format!("{header}{open}\nsetup()"), files),
            ["wrapper@5"],
            "{open}"
        );
    }
}
