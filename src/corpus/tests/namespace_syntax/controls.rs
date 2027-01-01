//! Regression controls for namespace syntax.
use super::*;

/// A regular expression syntax error in an unselected arm prevents module evaluation.
#[test]
pub(super) fn single_conditional_namespace_load_refuses_invalid_regex() {
    assert_conditional_namespace_helper_unproved(include_str!(
        "../../../../tests/fixtures/conditional-namespace-load/invalid-regex.txt"
    ));
}

/// A static import belongs at module scope even when its arm never runs.
#[test]
pub(super) fn single_conditional_namespace_load_refuses_nested_static_import() {
    let helper = include_str!(
        "../../../../tests/fixtures/conditional-namespace-load/nested-static-import.txt"
    );
    assert_conditional_namespace_helper_unproved(helper);
    assert_conditional_namespace_helper_unproved(&helper.replace("if (true)", "if (false)"));
}

/// TypeScript can erase an empty named import. A bare import still evaluates the barrel.
#[test]
pub(super) fn single_conditional_namespace_load_refuses_empty_named_import() {
    let root =
        include_str!("../../../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let barrel = include_str!("../../../../fixtures/oracle/conditional-namespace-load/barrel.ts");
    let helper = include_str!("../../../../fixtures/oracle/conditional-namespace-load/helper.ts");
    for (import, loads) in [
        ("import {} from './barrel'", 0),
        ("import './barrel' with {}", 0),
        ("import /* side effect */ './barrel'", 1),
    ] {
        let root = root.replace("import './barrel'", import);
        assert_owned_conditional_namespace_route(
            &[
                ("conditional.test.ts", &root),
                ("barrel.ts", barrel),
                ("helper.ts", helper),
            ],
            loads,
        );
    }
}

/// A transform may reject a decorator in a callback before the helper can register a test.
#[test]
pub(super) fn single_conditional_namespace_load_refuses_parameter_decorator() {
    assert_conditional_namespace_helper_unproved(include_str!(
        "../../../../tests/fixtures/conditional-namespace-load/parameter-decorator.ts"
    ));
}

/// Vite can resolve a deferred literal dynamic import before module evaluation.
#[test]
pub(super) fn single_conditional_namespace_load_refuses_dynamic_import() {
    assert_conditional_namespace_helper_unproved(include_str!(
        "../../../../tests/fixtures/conditional-namespace-load/dynamic-import.ts"
    ));
}

/// An unselected arm can still contribute a module-scope binding.
#[test]
pub(super) fn single_conditional_namespace_load_refuses_hoisted_binding() {
    let root =
        include_str!("../../../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let barrel = include_str!("../../../../fixtures/oracle/conditional-namespace-load/barrel.ts");
    let helper = include_str!(
        "../../../../tests/fixtures/conditional-namespace-load/ssr-hoisted-binding.js"
    );
    let block_scoped = helper.replace("var __vite_ssr_import_0__", "let __vite_ssr_import_0__");
    for (helper, loads) in [(helper, 0), (block_scoped.as_str(), 1)] {
        assert_owned_conditional_namespace_route(
            &[
                ("conditional.test.ts", root),
                ("barrel.ts", barrel),
                ("helper.js", helper),
            ],
            loads,
        );
    }
}

/// SSR can introduce a superclass alias even for a class in an unselected arm.
#[test]
pub(super) fn single_conditional_namespace_load_refuses_ssr_superclass_alias() {
    let root =
        include_str!("../../../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let barrel = include_str!("../../../../fixtures/oracle/conditional-namespace-load/barrel.ts");
    let helper =
        include_str!("../../../../tests/fixtures/conditional-namespace-load/ssr-class-binding.js");
    let no_superclass = helper.replace(" extends __vite_ssr_import_0__", "");
    for (helper, loads) in [(helper, 0), (no_superclass.as_str(), 1)] {
        assert_owned_conditional_namespace_route(
            &[
                ("conditional.test.ts", root),
                ("barrel.ts", barrel),
                ("helper.js", helper),
            ],
            loads,
        );
    }
}

/// The same worker can reuse a helper module before a second test file is collected.
#[test]
pub(super) fn single_conditional_namespace_load_refuses_shared_workers() {
    let root =
        include_str!("../../../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let barrel = include_str!("../../../../fixtures/oracle/conditional-namespace-load/barrel.ts");
    let helper = include_str!("../../../../fixtures/oracle/conditional-namespace-load/helper.ts");
    let config =
        include_str!("../../../../tests/fixtures/conditional-namespace-load/nonisolated.config.ts");
    let project =
        include_str!("../../../../tests/fixtures/conditional-namespace-load/project.config.ts");
    let workspace =
        include_str!("../../../../tests/fixtures/conditional-namespace-load/workspace.json");
    let projects =
        include_str!("../../../../tests/fixtures/conditional-namespace-load/projects.ts");
    let callers = ["conditional.test.ts", "second-conditional.test.ts"];
    let config_cases = [
        (None, 1),
        (Some(("vitest.config.ts", config)), 0),
        (Some(("vitest.workspace.json", workspace)), 0),
        (Some(("vitest.projects.json", workspace)), 0),
        (Some(("vitest.projects.ts", projects)), 0),
    ];
    for (config, loads) in config_cases {
        let mut files = vec![
            (callers[0], root),
            (callers[1], root),
            ("barrel.ts", barrel),
            ("helper.ts", helper),
            ("project.config.ts", project),
        ];
        files.extend(config);
        let outcomes = corpora(&files, &callers);
        assert_eq!(outcomes.len(), callers.len());
        for (path, corpus) in callers.into_iter().zip(outcomes) {
            assert_conditional_namespace_corpus(path, corpus, loads);
        }
    }
}

/// Scanning a nested package does not put it in an independently configured worker.
#[test]
pub(super) fn single_conditional_namespace_load_refuses_parent_worker_config() {
    let root =
        include_str!("../../../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let barrel = include_str!("../../../../fixtures/oracle/conditional-namespace-load/barrel.ts");
    let helper = include_str!("../../../../fixtures/oracle/conditional-namespace-load/helper.ts");
    let config =
        include_str!("../../../../tests/fixtures/conditional-namespace-load/nonisolated.config.ts");
    let callers = ["conditional.test.ts", "second-conditional.test.ts"];
    for (config, loads) in [(None, 1), (Some(("vitest.config.ts", config)), 0)] {
        let mut files = vec![
            ("packages/foo/conditional.test.ts", root),
            ("packages/foo/second-conditional.test.ts", root),
            ("packages/foo/barrel.ts", barrel),
            ("packages/foo/helper.ts", helper),
        ];
        files.extend(config);
        let outcomes = runs_under("packages/foo", &files, &[&callers]).remove(0);
        assert_eq!(outcomes.len(), callers.len());
        for (path, corpus) in callers.into_iter().zip(outcomes) {
            assert_conditional_namespace_corpus(path, corpus, loads);
        }
    }
}

/// Untransformed module syntax must be accepted even by Node releases without resource declarations.
#[test]
pub(super) fn single_conditional_namespace_load_refuses_resource_declarations() {
    let root =
        include_str!("../../../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let barrel = include_str!("../../../../fixtures/oracle/conditional-namespace-load/barrel.ts");
    let helper =
        include_str!("../../../../tests/fixtures/conditional-namespace-load/using-resource.mjs");
    for (declaration, loads) in [("const", 1), ("using", 0), ("await using", 0)] {
        let helper = helper.replace("using resource", &format!("{declaration} resource"));
        assert_owned_conditional_namespace_route(
            &[
                ("conditional.test.ts", root),
                ("barrel.ts", barrel),
                ("helper.mjs", helper.as_str()),
            ],
            loads,
        );
    }
}

/// The helper's own transform can fail even though the barrel's import resolves.
#[test]
pub(super) fn single_conditional_namespace_load_refuses_unresolved_transform_config() {
    let root =
        include_str!("../../../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let barrel = include_str!("../../../../fixtures/oracle/conditional-namespace-load/barrel.ts")
        .replace("'./helper'", "'./src/helper'");
    let helper = include_str!("../../../../fixtures/oracle/conditional-namespace-load/helper.ts");
    let config = include_str!(
        "../../../../tests/fixtures/conditional-namespace-load/transform-tsconfig.json"
    );
    for (base, loads) in [(Some(("src/base.json", "{}")), 1), (None, 0)] {
        let mut files = vec![
            ("conditional.test.ts", root),
            ("barrel.ts", barrel.as_str()),
            ("src/helper.ts", helper),
            ("src/tsconfig.json", config),
        ];
        files.extend(base);
        assert_owned_conditional_namespace_route(&files, loads);
    }
}
