//! Regression controls for namespace dependencies.
use super::*;

/// The owned single-provider load adds one record and keeps the direct duplicate eligible.
#[test]
pub(super) fn single_conditional_namespace_load_keeps_owned_duplicate() {
    let inputs = [
        (
            "conditional.test.ts",
            include_str!(
                "../../../../fixtures/oracle/conditional-namespace-load/conditional.test.ts"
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
    ];
    let [corpus] = corpora(&inputs, &["conditional.test.ts"])
        .try_into()
        .unwrap();
    assert_eq!(corpus.tests.len(), 3);
    assert_eq!(
        corpus.exclusions().get(&Exclusion::RegisteredElsewhere),
        Some(&1)
    );
    assert_eq!(
        corpus
            .sites
            .iter()
            .map(|site| (site.kind, site.line))
            .collect::<Vec<_>>(),
        [("module-load", 2), ("test", 4), ("test", 5)]
    );
    let outcome = owned_findings("conditional.test.ts", corpus);
    assert_eq!(outcome.findings.len(), 1);
    assert_eq!(outcome.findings[0].rule, crate::model::Rule::DuplicateTest);
    assert_eq!(
        outcome.findings[0].titles,
        ["conditional namespace left", "conditional namespace right"]
    );
}

/// Wider helpers use the same shared syntax evidence as skipped registration operands.
#[test]
pub(super) fn shallow_module_syntax_supports_conditional_loads() {
    let root =
        include_str!("../../../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let barrel = include_str!("../../../../fixtures/oracle/conditional-namespace-load/barrel.ts");
    let owned = include_str!("../../../../fixtures/oracle/conditional-namespace-load/helper.ts");
    for (count, loads) in [(0, 1), (512, 1), (4096, 0)] {
        let helper = format!("{}{owned}", "0;".repeat(count));
        assert_owned_conditional_namespace_route(
            &[
                ("conditional.test.ts", root),
                ("barrel.ts", barrel),
                ("helper.ts", &helper),
            ],
            loads,
        );
    }
    for invalid in [
        include_str!(
            "../../../../tests/fixtures/conditional-namespace-load/semantic-early-error.txt"
        ),
        include_str!("../../../../tests/fixtures/conditional-namespace-load/invalid-regex.txt"),
        include_str!(
            "../../../../tests/fixtures/conditional-namespace-load/nested-static-import.txt"
        ),
    ] {
        assert_conditional_namespace_helper_unproved(&format!("{}{invalid}", "0;".repeat(512)));
    }
    for exports in [
        "export default 1;export default 2;",
        "const item=1;export {item};export {item};",
        include_str!(
            "../../../../tests/fixtures/conditional-namespace-load/sloppy-block-functions.txt"
        ),
    ] {
        assert_conditional_namespace_helper_unproved(&format!(
            "{}{exports}{owned}",
            "0;".repeat(512)
        ));
    }
}

/// Owned static dependency fixtures preserve the direct duplicate while refusing mocked routes.
#[test]
pub(super) fn single_conditional_namespace_load_allows_safe_static_dependencies() {
    for (entry, files, loads) in STATIC_DEPENDENCY_CASES {
        let [corpus] = corpora(files, &[entry]).try_into().unwrap();
        assert_conditional_namespace_corpus(entry, corpus, loads);
    }
}

/// Escaped mock aliases, unsafe dependencies, and multi/repeated providers stay unproved.
#[test]
pub(super) fn single_conditional_namespace_load_refuses_unsafe_dependencies_and_escaped_mocks() {
    let root =
        include_str!("../../../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let helper = include_str!("../../../../fixtures/oracle/conditional-namespace-load/helper.ts");
    let barrel = "import './dep'; export * as helper from './helper';";
    for (dep, loads) in UNSAFE_DEPENDENCIES {
        assert_owned_conditional_namespace_route(
            &[
                ("conditional.test.ts", root),
                ("barrel.ts", barrel),
                ("dep.ts", dep),
                ("other.ts", "export const other = 1;"),
                ("helper.ts", helper),
            ],
            loads,
        );
    }
    // Distinct conditional helpers stay unproved, and so does a namespace re-export declared in
    // the test file itself, which forwards no load of its own. A helper two barrels share is one
    // provider, counted once where the first import that reaches it stands.
    for (test_src, barrel_src) in [
        (
            root,
            "export * as a from './helper'; export * as b from './helper2';",
        ),
        (
            "import { expect, test } from 'vitest'; export * as setup from './safe'; import './barrel';\n\
             test('left', () => expect(11).toBe(11)); test('right', () => expect(11).toBe(11));",
            "export * as helper from './helper';",
        ),
    ] {
        assert_owned_conditional_namespace_route(
            &[
                ("conditional.test.ts", test_src),
                ("barrel.ts", barrel_src),
                ("barrel2.ts", "export * as helper from './helper';"),
                ("safe.ts", "export const label = 'ok';"),
                ("helper.ts", helper),
                ("helper2.ts", helper),
            ],
            0,
        );
    }
    assert_broken_dependency_configuration(root, helper);
}

/// An unproved dependency skips the relative-source check its link cannot use.
#[test]
pub(super) fn unproved_dependency_skips_its_relative_source_check() {
    let root =
        include_str!("../../../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let helper = include_str!("../../../../fixtures/oracle/conditional-namespace-load/helper.ts");
    let files = [
        ("conditional.test.ts", root),
        (
            "barrel.ts",
            "import './safe'; import './unsafe'; export * as helper from './helper';",
        ),
        ("safe.ts", "export const label = 'ok';"),
        (
            "unsafe.ts",
            "import { vi } from 'vitest'; export const mocks = vi;",
        ),
        ("helper.ts", helper),
    ];
    let before = crate::lang::UNIQUE_RELATIVE_CHECKS.with(|count| count.get());
    let [corpus] = corpora(&files, &["conditional.test.ts"])
        .try_into()
        .unwrap();
    let checks = crate::lang::UNIQUE_RELATIVE_CHECKS.with(|count| count.get()) - before;
    assert_conditional_namespace_corpus("conditional.test.ts", corpus, 0);
    // The barrel and its proved safe dependency check their links; the helper's namespace
    // re-export answers from a different route, and the mock-alias dependency — which cannot
    // prove safety — skips the metadata work its link admission would discard anyway.
    assert_eq!(checks, 2, "safe links only");
}

/// A candidate-less root leaves its transform config unread; a candidate root reads it.
#[test]
pub(super) fn candidateless_root_skips_the_transform_config_lookup() {
    // No namespace-load candidate: the broken ancestor config is never looked at.
    let [corpus] = corpora(
        &[
            (
                "plain.test.ts",
                "import { test } from 'vitest'; test('a', () => expect(1).toBe(1));",
            ),
            ("tsconfig.json", r#"{"extends":"./missing.json"}"#),
        ],
        &["plain.test.ts"],
    )
    .try_into()
    .unwrap();
    assert_eq!(corpus.tests.len(), 1);
    assert_eq!(
        crate::lang::TRANSFORM_KNOWN_CHECKS.with(|count| count.get()),
        0,
        "a candidate-less root must not look up its transform config"
    );
    // The same project shape with a working config proves the route, and the root's own
    // config is read as the last gate of its candidate.
    let root =
        include_str!("../../../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let helper = include_str!("../../../../fixtures/oracle/conditional-namespace-load/helper.ts");
    let files = [
        ("conditional.test.ts", root),
        (
            "barrel.ts",
            "import './dep'; export * as helper from './helper';",
        ),
        ("dep.ts", "export const label = 'ok';"),
        ("helper.ts", helper),
    ];
    let [corpus] = corpora(&files, &["conditional.test.ts"])
        .try_into()
        .unwrap();
    assert_conditional_namespace_corpus("conditional.test.ts", corpus, 1);
    assert!(
        crate::lang::TRANSFORM_KNOWN_CHECKS.with(|count| count.get()) > 0,
        "a candidate root reads its transform config"
    );
}
