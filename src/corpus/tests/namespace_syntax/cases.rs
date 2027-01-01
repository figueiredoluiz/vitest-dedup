//! Regression controls for namespace syntax.
use super::*;

/// An inert ?raw dependency never reads its transform config, even with a broken ancestor.
#[test]
pub(super) fn raw_dependency_skips_the_transform_config_lookup() {
    let before = crate::lang::TRANSFORM_KNOWN_CHECKS.with(|count| count.get());
    let [corpus] = corpora(
        &[
            (
                "raw.test.ts",
                "import { expect, test } from 'vitest';\n\
                 import raw from './sub/asset.ts?raw'\n\
                 test('left', () => expect(raw).toBeDefined());\n\
                 test('right', () => expect(raw).toBeDefined());",
            ),
            ("sub/asset.ts", "export const asset = 'x';"),
            ("sub/tsconfig.json", r#"{"extends":"./missing.json"}"#),
        ],
        &["raw.test.ts"],
    )
    .try_into()
    .unwrap();
    assert_eq!(corpus.tests.len(), 2);
    assert_eq!(
        crate::lang::TRANSFORM_KNOWN_CHECKS.with(|count| count.get()) - before,
        0,
        "an inert ?raw dependency must not look up its transform config"
    );
}

/// A barrel whose own transform config is broken withholds the load its helpers feed.
#[test]
pub(super) fn broken_barrel_config_withholds_the_load() {
    let root = "import { expect, test } from 'vitest';\n\
                import './sub/barrel'\n\
                test('conditional namespace left', () => expect(11).toBe(11));\n\
                test('conditional namespace right', () => expect(11).toBe(11));";
    let helper = include_str!("../../../../fixtures/oracle/conditional-namespace-load/helper.ts");
    let files = [
        ("conditional.test.ts", root),
        ("sub/barrel.ts", "export * as helper from '../helper'"),
        ("helper.ts", helper),
        ("sub/tsconfig.json", r#"{"extends":"./missing.json"}"#),
    ];
    let [corpus] = corpora(&files, &["conditional.test.ts"])
        .try_into()
        .unwrap();
    assert_conditional_namespace_corpus("conditional.test.ts", corpus, 0);
}

/// A dependency's own unproved project edge, mock re-export, or receiver escape withholds the load.
#[test]
pub(super) fn single_conditional_namespace_load_refuses_unproved_dependency_graphs() {
    let root =
        include_str!("../../../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let helper = include_str!("../../../../fixtures/oracle/conditional-namespace-load/helper.ts");
    let barrel = "import './dep'; export * as helper from './helper';";
    for dep in [
        // An unresolved project edge leaves what the dependency evaluates unknown.
        "import './missing'; export const label = 'ok';",
        // A dependency that re-exports the mocking receiver can mock the helper later.
        "export { vi as mocks } from 'vitest';",
        "export * from 'vitest';",
        "export * as v from 'vitest';",
        // An exported alias of the mocking receiver escapes to its consumer.
        "import { vi } from 'vitest'; export const mocks = vi;",
        "import * as vitest from 'vitest'; export const ns = vitest;",
        // An awaited dynamic import in the dependency can install a mock.
        "await import('./mock-helper'); export {}",
        // The dependency reads `import.meta` or requires a module outside the static graph.
        "export const mode = import.meta.env.MODE;",
        "const loaded = require('./other'); export const label = loaded;",
    ] {
        assert_owned_conditional_namespace_route(
            &[
                ("conditional.test.ts", root),
                ("barrel.ts", barrel),
                ("dep.ts", dep),
                ("helper.ts", helper),
                ("mock-helper.ts", "vi.mock('./helper', () => ({}));"),
                ("other.ts", "export const other = 1;"),
            ],
            0,
        );
    }
    // The helper itself importing an opaque project module withholds the load.
    assert_owned_conditional_namespace_route(
        &[
            ("conditional.test.ts", root),
            ("barrel.ts", "export * as helper from './helper';"),
            (
                "helper.ts",
                "import { test } from 'vitest'; import './opaque'; if (true) test('helper', () => {});",
            ),
            ("opaque.ts", "export const value = Date.now();"),
        ],
        0,
    );
}

/// Only a selected ordinary test and the isolated namespace route add a new load.
#[test]
pub(super) fn single_conditional_namespace_load_requires_proved_evaluation() {
    for &(root, barrel, body, loads) in EVALUATION_CASES {
        let helper = format!("import {{ test }} from 'vitest'; {body}");
        let [corpus] = corpora(
            &[
                ("case.test.ts", root),
                ("barrel.ts", barrel),
                ("inner.ts", BARREL),
                ("helper.ts", &helper),
                ("other.ts", "export const other = 1;"),
            ],
            &["case.test.ts"],
        )
        .try_into()
        .unwrap();
        assert_eq!(corpus.tests.len(), loads + 1, "{root} / {barrel} / {body}");
        assert_eq!(
            corpus
                .exclusions()
                .get(&Exclusion::RegisteredElsewhere)
                .copied()
                .unwrap_or_default(),
            loads,
            "{root} / {barrel} / {body}"
        );
    }
}

/// A transformed dependency can interrupt collection despite the explicit side-effect import.
#[test]
pub(super) fn single_conditional_namespace_load_refuses_owned_eager_glob() {
    let [corpus] = corpora(
        &[
            (
                "eager-glob.test.ts",
                include_str!(
                    "../../../../fixtures/oracle/conditional-namespace-load/eager-glob.test.ts"
                ),
            ),
            (
                "glob-setup.ts",
                include_str!(
                    "../../../../fixtures/oracle/conditional-namespace-load/glob-setup.ts"
                ),
            ),
            (
                "barrel.ts",
                include_str!("../../../../fixtures/oracle/conditional-namespace-load/barrel.ts"),
            ),
            (
                "helper.ts",
                include_str!("../../../../fixtures/oracle/conditional-namespace-load/helper.ts"),
            ),
        ],
        &["eager-glob.test.ts"],
    )
    .try_into()
    .unwrap();
    assert_eq!(corpus.tests.len(), 1);
    assert_eq!(
        corpus.tests[0].title.as_deref(),
        Some("glob retains direct test")
    );
    assert!(!corpus
        .exclusions()
        .contains_key(&Exclusion::RegisteredElsewhere));
}

/// The root and the helper may need runtime imports for expressions in otherwise deferred bodies.
#[test]
pub(super) fn single_conditional_namespace_load_refuses_implicit_import_syntax() {
    for body in [
        "import.meta.glob('./setup/*.ts', { eager: true })",
        "<div />",
        "<></>",
    ] {
        for in_helper in [false, true] {
            let direct = if in_helper { "0" } else { body };
            let indirect = if in_helper { body } else { "0" };
            let root = format!(
                "import {{ test }} from 'vitest'; import './barrel'; test('root', () => {direct});"
            );
            let helper = format!(
                "import {{ test }} from 'vitest'; if (true) test('helper', () => {indirect});"
            );
            let [corpus] = corpora(
                &[
                    ("case.test.tsx", &root),
                    ("barrel.ts", "export * as helper from './helper';"),
                    ("helper.tsx", &helper),
                ],
                &["case.test.tsx"],
            )
            .try_into()
            .unwrap();
            assert_eq!(corpus.tests.len(), 1, "{body}, in helper: {in_helper}");
            assert_eq!(corpus.tests[0].title.as_deref(), Some("root"));
        }
    }
}

/// A helper cannot register when a named framework export is missing at the linked version.
#[test]
pub(super) fn single_conditional_namespace_load_refuses_missing_framework_export() {
    assert_conditional_namespace_helper_unproved(include_str!(
        "../../../../tests/fixtures/conditional-namespace-load/missing-framework-export.ts"
    ));
}

/// Syntax recovered by the parser cannot establish a load even in an unselected arm.
#[test]
pub(super) fn single_conditional_namespace_load_refuses_recovered_syntax() {
    let helper =
        include_str!("../../../../tests/fixtures/conditional-namespace-load/recovered-syntax.txt");
    let parsed = crate::lang::parse(std::path::Path::new("helper.ts"), helper).unwrap();
    assert!(parsed.parse_errors > 0);
    assert_conditional_namespace_helper_unproved(helper);
}

/// An early syntax error in an unselected arm still prevents module evaluation.
#[test]
pub(super) fn single_conditional_namespace_load_refuses_semantic_early_error() {
    let helper = include_str!(
        "../../../../tests/fixtures/conditional-namespace-load/semantic-early-error.txt"
    );
    let parsed = crate::lang::parse(std::path::Path::new("helper.ts"), helper).unwrap();
    assert_eq!(parsed.parse_errors, 0);
    assert_conditional_namespace_helper_unproved(helper);
}

/// Vitest checks hoisted calls even in an unselected arm, including computed identifiers.
#[test]
pub(super) fn single_conditional_namespace_load_refuses_computed_hoist() {
    assert_conditional_namespace_helper_unproved(include_str!(
        "../../../../tests/fixtures/conditional-namespace-load/computed-hoisted.ts"
    ));
}
