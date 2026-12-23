use super::*;

/// What an imported wrapper registers crosses modules and barrel re-exports.
#[test]
fn an_imported_wrapper_keeps_its_reach_through_re_exports() {
    let files = [
        (
            "server.ts",
            "import { beforeAll, afterAll } from 'vitest'\n\
             export function setupServer() { beforeAll(() => {}); afterAll(() => {}) }",
        ),
        (
            "cases.ts",
            "import { test } from 'vitest'\nexport function cases() { test('t', () => {}) }",
        ),
        (
            "barrel.ts",
            "export { setupServer } from './server'\n\
             export { cases as named } from './cases'\n\
             export * from './cases'",
        ),
        (
            "aliases.ts",
            "import { beforeEach } from 'vitest'\nimport { cases } from './cases'\n\
             export const kept = beforeEach\nlet moved = beforeEach\nmoved = cases\nexport { moved }",
        ),
    ];
    assert_imported_hook_alias_and_argument_reach(&files);
    assert_eq!(
        wrapper_calls(
            "import { setupServer, cases, named } from './barrel'\nsetupServer()\ncases()\nnamed()",
            &files
        ),
        ["hook-wrapper@2", "wrapper@3", "wrapper@4"]
    );
    assert_eq!(
        wrapper_calls(
            "import { setupServer } from './server'\nsetupServer()",
            &files
        ),
        ["hook-wrapper@2"]
    );
}

fn assert_imported_hook_alias_and_argument_reach(files: &[(&str, &str)]) {
    // A hook alias exported as is stays hooks-only; one reassigned may hold anything.
    assert_eq!(
        wrapper_calls(
            "import { kept, moved } from './aliases'\nkept(() => {})\nmoved(() => {})",
            files
        ),
        ["hook-wrapper@2", "wrapper@3"]
    );
    // Arguments are evaluated before the call: one that runs code may register a test.
    assert_eq!(
        wrapper_calls(
            "import { setupServer } from './server'\nimport * as h from './cases'\n\
             setupServer('a', () => {})\nsetupServer(h.cases())\nsetupServer`${h.cases()}`",
            files
        ),
        [
            "hook-wrapper@3",
            "wrapper@4",
            "wrapper@4",
            "wrapper@5",
            "wrapper@5"
        ]
    );
}

/// Only a call of a hooks-only wrapper, or of an alias of it, is hooks-only: a member of it, read
/// or destructured, or a call of what it returns is any value, which may register a test.
#[test]
fn a_member_of_a_hooks_only_wrapper_may_register_tests() {
    let files = [(
        "setup.ts",
        "import { beforeEach, test } from 'vitest'\n\
         export function setup() { beforeEach(() => {}) }\n\
         setup.test = test",
    )];
    assert_eq!(
        wrapper_calls(
            "import { setup } from './setup'\nconst alias = setup\nconst member = setup.test\n\
             setup()\nalias()\nsetup.test('hidden', () => {})\nmember('also', () => {})",
            &files
        ),
        ["hook-wrapper@4", "hook-wrapper@5", "wrapper@6", "wrapper@7"]
    );
    assert_eq!(
        wrapper_calls(
            "import { setup } from './setup'\nconst { test: register } = setup\n\
             const [first] = setup\nsetup()\nregister('hidden', () => {})\nfirst()",
            &files
        ),
        ["hook-wrapper@4", "wrapper@5", "wrapper@6"]
    );
}

/// A hooks-only helper calling a function that only reads a registration function as a value may
/// register tests.
#[test]
fn a_helper_reading_a_registration_function_may_register_tests() {
    let files = [(
        "cases.ts",
        "import { beforeEach, test } from 'vitest'\n\
         function cases() { [test].forEach((t) => t('hidden', () => {})) }\n\
         export function setup() { beforeEach(() => {}); cases() }\n\
         export function hooks() { beforeEach(() => {}) }",
    )];
    assert_eq!(
        wrapper_calls(
            "import { setup, hooks } from './cases'\nsetup()\nhooks()",
            &files
        ),
        ["wrapper@2", "hook-wrapper@3"]
    );
}
