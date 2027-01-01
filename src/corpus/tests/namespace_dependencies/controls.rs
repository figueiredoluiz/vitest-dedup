//! Regression controls for namespace dependencies.
use super::*;

/// A broken tests-directory config withholds the conditional namespace load, and repairing it
/// admits the load; the dependencies at the config-free project root stay provable throughout.
#[test]
pub(super) fn tests_config_gates_the_conditional_namespace_load() {
    let root_test = "import { expect, test } from 'vitest';\n\
         import '../barrel'\n\
         test('conditional namespace left', () => expect(11).toBe(11));\n\
         test('conditional namespace right', () => expect(11).toBe(11));";
    let helper = include_str!("../../../../fixtures/oracle/conditional-namespace-load/helper.ts");
    // The dependencies live at the config-free project root, outside the broken root config's
    // directory tree, so only the test root's own check can withhold the load.
    let broken_tests_config = [
        ("tests/conditional.test.ts", root_test),
        ("tests/tsconfig.json", r#"{"extends":"./missing.json"}"#),
        ("barrel.ts", "export * as helper from './helper';"),
        ("helper.ts", helper),
    ];
    let [corpus] = corpora(&broken_tests_config, &["tests/conditional.test.ts"])
        .try_into()
        .unwrap();
    assert_conditional_namespace_corpus("tests/conditional.test.ts", corpus, 0);
    // Repairing only the tests config admits the load.
    let repaired_tests_config = [
        ("tests/conditional.test.ts", root_test),
        ("tests/tsconfig.json", "{}"),
        ("barrel.ts", "export * as helper from './helper';"),
        ("helper.ts", helper),
    ];
    let [corpus] = corpora(&repaired_tests_config, &["tests/conditional.test.ts"])
        .try_into()
        .unwrap();
    assert_conditional_namespace_corpus("tests/conditional.test.ts", corpus, 1);
}

/// A second provider reached only through a root-level star re-export withholds the load,
/// while an inert star dependency keeps the single-provider route admitted.
#[test]
pub(super) fn two_providers_through_root_star_withhold_the_load() {
    let root = |star: &str| {
        format!(
            "import {{ expect, test }} from 'vitest';\n\
             import './barrel'\n\
             {star}\n\
             test('conditional namespace left', () => expect(11).toBe(11));\n\
             test('conditional namespace right', () => expect(11).toBe(11));"
        )
    };
    let helper = include_str!("../../../../fixtures/oracle/conditional-namespace-load/helper.ts");
    let helper2 = helper.replace("selected helper case", "selected helper2 case");

    // The star re-export reaches a second conditional namespace provider: withhold.
    let star = root("export * from './other-barrel'");
    let two = [
        ("conditional.test.ts", star.as_str()),
        ("barrel.ts", "export * as helper from './helper'"),
        ("other-barrel.ts", "export * as helper2 from './helper2'"),
        ("helper.ts", helper),
        ("helper2.ts", helper2.as_str()),
    ];
    let [corpus] = corpora(&two, &["conditional.test.ts"]).try_into().unwrap();
    assert_conditional_namespace_corpus("conditional.test.ts", corpus, 0);

    // The same star to an inert dependency leaves the single-provider route admitted.
    let inert = root("export * from './dep'");
    let one = [
        ("conditional.test.ts", inert.as_str()),
        ("barrel.ts", "export * as helper from './helper'"),
        ("dep.ts", "export const label = 'ok';"),
        ("helper.ts", helper),
    ];
    let [corpus] = corpora(&one, &["conditional.test.ts"]).try_into().unwrap();
    assert_conditional_namespace_corpus("conditional.test.ts", corpus, 1);
}

/// One owned multi-file corpus: the entry to analyze, its files, and the expected loads.
pub(super) type DependencyCase<'a> = (&'a str, &'a [(&'a str, &'a str)], usize);
pub(super) const STATIC_HELPER: &str =
    include_str!("../../../../fixtures/oracle/conditional-namespace-load/helper.ts");
pub(super) const STATIC_DEPENDENCY_CASES: [DependencyCase; 3] = [
(
"dependency.test.ts",
&[
(
"dependency.test.ts",
include_str!("../../../../fixtures/oracle/conditional-namespace-load/dependency.test.ts"),
),
(
"dependency-barrel.ts",
include_str!("../../../../fixtures/oracle/conditional-namespace-load/dependency-barrel.ts"),
),
(
"safe-dep.ts",
include_str!("../../../../fixtures/oracle/conditional-namespace-load/safe-dep.ts"),
),
("helper.ts", STATIC_HELPER),
],
1,
),
(
"alias-mocked.test.ts",
&[
(
"alias-mocked.test.ts",
include_str!("../../../../fixtures/oracle/conditional-namespace-load/alias-mocked.test.ts"),
),
(
"alias-mocked-barrel.ts",
include_str!("../../../../fixtures/oracle/conditional-namespace-load/alias-mocked-barrel.ts"),
),
(
"alias-mock.ts",
include_str!("../../../../fixtures/oracle/conditional-namespace-load/alias-mock.ts"),
),
(
"mock-alias-api.ts",
include_str!("../../../../fixtures/oracle/conditional-namespace-load/mock-alias-api.ts"),
),
("helper.ts", STATIC_HELPER),
],
0,
),
(
"dependency-mocked.test.ts",
&[
(
"dependency-mocked.test.ts",
include_str!("../../../../fixtures/oracle/conditional-namespace-load/dependency-mocked.test.ts"),
),
(
"dependency-mocked-barrel.ts",
include_str!("../../../../fixtures/oracle/conditional-namespace-load/dependency-mocked-barrel.ts"),
),
(
"mock-helper.ts",
include_str!("../../../../fixtures/oracle/conditional-namespace-load/mock-helper.ts"),
),
("helper.ts", STATIC_HELPER),
],
0,
),
];

/// Owned cases for the unsafe dependencies matrix.
pub(super) const UNSAFE_DEPENDENCIES: [(&str, usize); 23] = [
    ("export const label = 'ok';", 1),
    ("export function makeLabel() { return 'ok'; }", 1),
    ("const label = 'ok'; export { label };", 1),
    ("export default function makeLabel() { return 'ok'; }", 1),
    ("export default 1;", 1),
    ("import { vi } from 'vitest'; export const mocks = vi;", 0),
    (
        "import { vi } from 'vitest'; const a = vi; export const mocks = a;",
        0,
    ),
    (
        "import { vi } from 'vitest'; const mocks = vi; export { mocks };",
        0,
    ),
    (
        "import { vi } from 'vitest'; const mocks = vi; export default mocks;",
        0,
    ),
    ("import * as v from 'vitest'; export const ns = v;", 0),
    ("export { vi as mocks } from 'vitest';", 0),
    ("export * from 'vitest';", 0),
    ("export * as v from 'vitest';", 0),
    (
        "import { vi } from 'vitest'; const m = 'mock'; vi[m]('./helper', () => ({}));",
        0,
    ),
    ("import { vi } from 'vitest'; vi.resetModules();", 0),
    ("await import('./other'); export {};", 0),
    ("throw new Error('boom');", 0),
    ("export const __vite_ssr_exports__ = 1;", 0),
    ("export const value = Date.now();", 0),
    ("export let value = 1;", 0),
    // A callable `then` on the export surface is invoked by the module runner's
    // thenable check even for a static side-effect import (aborts or hangs collection).
    ("export function then() { return 'x'; }", 0),
    ("function then() { return 'x'; } export { then };", 0),
    ("export const label = 'ok'; export { label as then };", 0),
];

/// Check the assert broken dependency configuration regression control.
pub(super) fn assert_broken_dependency_configuration(root: &str, helper: &str) {
    // A dependency with a broken tsconfig.json or syntax error invalidates the load.
    assert_owned_conditional_namespace_route(
        &[
            ("conditional.test.ts", root),
            (
                "barrel.ts",
                "import './sub/dep'; export * as helper from './helper';",
            ),
            ("sub/dep.ts", "export const label = 'ok';"),
            ("sub/tsconfig.json", r#"{"extends":"./missing.json"}"#),
            ("helper.ts", helper),
        ],
        0,
    );
}
