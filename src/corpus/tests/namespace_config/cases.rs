//! Regression controls for namespace config.
use super::*;

/// A project configuration admits the namespace load only when it proves that every test file
/// evaluates its imports in a module registry of its own.
#[test]
pub(super) fn configured_isolation_gates_the_conditional_namespace_load() {
    let root =
        include_str!("../../../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let helper = include_str!("../../../../fixtures/oracle/conditional-namespace-load/helper.ts");
    for &(config, loads) in ISOLATION_CASES {
        assert_configured_conditional_namespace_route(
            &[
                ("conditional.test.ts", root),
                ("barrel.ts", "export * as helper from './helper';"),
                ("helper.ts", helper),
                ("vitest.config.ts", config),
            ],
            loads,
        );
    }
    assert_config_suffixes(root, helper);
    assert_inherited_configurations(helper);
    assert_config_analysis_root(helper);
    assert_symlink_configuration(helper);
}

/// Supported Vite config loaders can reject an injected prelude before a hashbang.
#[test]
pub(super) fn conditional_isolation_withholds_hashbang_config() {
    let root =
        include_str!("../../../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let helper = include_str!("../../../../fixtures/oracle/conditional-namespace-load/helper.ts");
    for config in [
        "#!/usr/bin/env node\nexport default {};",
        "\u{feff}#!/usr/bin/env node\nexport default {};",
    ] {
        assert_owned_conditional_namespace_route(
            &[
                ("conditional.test.ts", root),
                ("barrel.ts", "export * as helper from './helper';"),
                ("helper.ts", helper),
                ("vitest.config.ts", config),
            ],
            0,
        );
    }
}

/// A project package or a declared replacement cannot prove wrapper identity.
#[test]
pub(super) fn conditional_isolation_refuses_project_wrappers() {
    let root =
        include_str!("../../../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let helper = include_str!("../../../../fixtures/oracle/conditional-namespace-load/helper.ts");
    for (package, config, loads) in WRAPPER_CASES {
        assert_configured_conditional_namespace_route(
            &[
                ("conditional.test.ts", root),
                ("barrel.ts", "export * as helper from './helper';"),
                ("helper.ts", helper),
                ("vitest.config.ts", config),
                ("package.json", package),
                (
                    "wrapper.mjs",
                    "export function defineConfig() { return { test: { isolate: false } } }",
                ),
            ],
            loads,
        );
    }
}

/// A BOM accepted by the config loader retains the named wrapper's isolation proof.
#[test]
pub(super) fn conditional_isolation_accepts_package_manifest_bom() {
    let root =
        include_str!("../../../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let helper = include_str!("../../../../fixtures/oracle/conditional-namespace-load/helper.ts");
    assert_configured_conditional_namespace_route(
        &[
            ("conditional.test.ts", root),
            ("barrel.ts", "export * as helper from './helper';"),
            ("helper.ts", helper),
            (
                "vitest.config.ts",
                "import { defineConfig } from 'vite';\nexport default defineConfig({});",
            ),
            (
                "package.json",
                "\u{feff}{\"name\":\"owned-project\",\"type\":\"module\"}",
            ),
        ],
        1,
    );
}

/// The old wrapper layout admits comments before a string option's colon.
#[test]
pub(super) fn conditional_isolation_retains_string_option_key_comments() {
    for (name, value) in [("environment", "node"), ("pool", "forks")] {
        for (option, loads) in [
            (format!("{name} /* : explanation */: '{value}'"), 1),
            (format!("{name}: /* explanation */ '{value}'"), 0),
        ] {
            let config = format!(
                "import {{ defineConfig }} from 'vite';\n\
                 export default defineConfig({{ test: {{ {option} }} }});"
            );
            assert_wrapped_conditional_namespace_route(&config, loads);
        }
    }
}

/// A wrapper import keeps the whitespace accepted by the previous scanner.
#[test]
pub(super) fn conditional_isolation_preserves_wrapper_import_whitespace() {
    for (gap, loads) in [(" ", 1), ("\t", 1), ("\u{00a0}", 0)] {
        let config = format!(
            "import {{ defineConfig }} from{gap}'vite';\nexport default defineConfig({{}});"
        );
        assert_wrapped_conditional_namespace_route(&config, loads);
    }
}

/// Runtime wrappers retain the line endings accepted by the original proof.
#[test]
pub(super) fn conditional_isolation_preserves_wrapper_line_endings() {
    for (newline, loads) in [
        ("\n", 1),
        ("\r\n", 1),
        ("\r", 0),
        ("\u{2028}", 0),
        ("\u{2029}", 0),
    ] {
        let config = format!(
            "import {{ defineConfig }} from 'vite';{newline}export default defineConfig({{}});"
        );
        assert_wrapped_conditional_namespace_route(&config, loads);
    }
}

/// Literal discovery filters only select the entry files whose registrations can be analyzed.
#[test]
pub(super) fn conditional_isolation_preserves_literal_discovery_filters() {
    for (filters, loads) in [
        ("include: ['**/*.test.ts'], exclude: ['other/**']", 1),
        ("exclude: []", 1),
        ("include: [...['**/*.test.ts']]", 0),
        ("include: ['**/*.test.ts', , 'other/**']", 0),
        ("exclude: ['other/**', 0]", 0),
        ("include: patterns()", 0),
    ] {
        let config = format!(
            "import {{ defineConfig }} from 'vite';\n\
             export default defineConfig({{ test: {{ {filters} }} }});"
        );
        assert_wrapped_conditional_namespace_route(&config, loads);
    }
}

/// Empty wrapper execution arrays accept the original whitespace spellings.
#[test]
pub(super) fn conditional_isolation_preserves_empty_array_whitespace() {
    for name in ["setupFiles", "globalSetup", "execArgv"] {
        for (contents, loads) in [("\t ", 1), ("\u{feff}", 1), ("\u{00a0}", 0), ("/* c */", 0)] {
            let config = format!(
                "import {{ defineConfig }} from 'vite';\n\
                 export default defineConfig({{ test: {{ {name}: [{contents}] }} }});"
            );
            assert_wrapped_conditional_namespace_route(&config, loads);
        }
    }
}
