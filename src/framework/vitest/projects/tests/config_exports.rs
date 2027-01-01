//! Existing config exports contracts, sharing the original fixtures.
use super::*;

/// TypeScript-only suffixes on a named config base do not hide its runtime object.
#[test]
fn named_config_bases_peel_supported_typescript_suffixes() {
    for (case, suffix) in [
        ("as-const-satisfies", "as const satisfies ViteUserConfig"),
        ("as-type", "as ViteUserConfig"),
        ("as-dotted-type", "as Namespace.ViteUserConfig"),
        ("satisfies", "satisfies ViteUserConfig"),
        ("non-null", "!"),
    ] {
        let directory = named_base_project(&format!(
                "import type\n{{ ViteUserConfig }} from './types' with {{ 'resolution-mode': 'import' }};\n\
                 export const base = {{ test: {{ globals: true }} }} {suffix};"
            ));

        assert_named_config_suffix(&directory, case);
    }

    for suffix in [
        "as const.Member",
        "as Namespace.",
        "as satisfies",
        "satisfies const",
    ] {
        let source = format!("export const base = {{ test: {{ globals: true }} }} {suffix};");
        let original: Vec<char> = source.chars().collect();
        let masked = mask_non_code(&source).unwrap();
        assert!(
            named_config_literal(&masked, &original, "base").is_none(),
            "an unsupported suffix must stay unreadable: {suffix}"
        );
    }

    let directory = named_base_project(
        "export const base = { test: { globals: true } } as const\n\
         && { test: { globals: false } };",
    );
    let refused = resolve_projects(directory.path());
    assert!(refused.has_unresolved_entries, "{refused:?}");
    assert!(refused
        .projects
        .iter()
        .all(|project| !matches!(project.globals, GlobalsDetection::Enabled { .. })));

    let directory = named_base_project(
        "export const base =\n\
         { test: { globals: true } } as const;",
    );
    let multiline = resolve_projects(directory.path());
    assert!(
        !multiline.has_unresolved_entries,
        "{:?}",
        multiline.diagnostics
    );
    assert_single_named_enabled(&multiline, "pkg");
}

/// A default export may follow one stable local `const`, but not a mutable or reused binding.
#[test]
fn merge_config_default_exports_follow_only_a_stable_const() {
    for declaration in [
        "const config = mergeConfig(base, defineProject({ test: { name: 'pkg' } }));",
        "const config =\nmergeConfig(base, defineProject({ test: { name: 'pkg' } }));",
    ] {
        let stable = default_const_outcome(declaration);
        assert!(!stable.has_unresolved_entries, "{:?}", stable.diagnostics);
        assert_single_named_enabled(&stable, "pkg");
    }

    for declaration in [
        "import type { Config } from './types';\nconst config = mergeConfig(base, defineProject({ test: { name: 'pkg' } }));",
        "import type * as ConfigTypes from './types';\nconst config = mergeConfig(base, defineProject({ test: { name: 'pkg' } }));",
        "import type Config from './types';\nconst config = mergeConfig(base, defineProject({ test: { name: 'pkg' } }));",
        "import type\n{ Config } from './types';\nconst config = mergeConfig(base, defineProject({ test: { name: 'pkg' } }));",
        "import type\n* as ConfigTypes\nfrom './types';\nconst config = mergeConfig(base, defineProject({ test: { name: 'pkg' } }));",
        "import type\nConfig\nfrom './types';\nconst config = mergeConfig(base, defineProject({ test: { name: 'pkg' } }));",
        "import type { Config } from './types' with { 'resolution-mode': 'import' };\nconst config = mergeConfig(base, defineProject({ test: { name: 'pkg' } }));",
    ] {
        let with_type_import = default_const_outcome(declaration);
        assert!(
            !with_type_import.has_unresolved_entries,
            "{with_type_import:?}"
        );
        assert_single_named_enabled(&with_type_import, "pkg");
    }

    for declaration in [
        "let config = mergeConfig(base, defineProject({ test: { name: 'pkg' } }));",
        "const config = mergeConfig(base, defineProject({ test: { name: 'pkg' } })); void config;",
        "const config = mergeConfig(base, defineProject({ test: { name: 'pkg' } })); eval('config.test.globals = false');",
        "const config = mergeConfig(base, defineProject({ test: { name: 'pkg' } })); base.test.globals = false;",
        "import.meta.url && (base.test.globals = false);\nconst config = mergeConfig(base, defineProject({ test: { name: 'pkg' } }));",
        "import type from './effect.mjs';\nconst config = mergeConfig(base, defineProject({ test: { name: 'pkg' } }));",
        "import type * ConfigTypes from './types';\nconst config = mergeConfig(base, defineProject({ test: { name: 'pkg' } }));",
        "import type { Config } from './types' with 'resolution-mode';\nconst config = mergeConfig(base, defineProject({ test: { name: 'pkg' } }));",
        "import type { Config } from './types' with { 'resolution-mode': 'import' } trailing;\nconst config = mergeConfig(base, defineProject({ test: { name: 'pkg' } }));",
        "import type { Config } from './types' with {};\nconst config = mergeConfig(base, defineProject({ test: { name: 'pkg' } }));",
        "import type { Config } from './types' with { 'other': 'import' };\nconst config = mergeConfig(base, defineProject({ test: { name: 'pkg' } }));",
    ] {
        let refused = default_const_outcome(declaration);
        assert!(refused.has_unresolved_entries, "{refused:?}");
        assert!(matches!(
            single_project(&refused).globals,
            GlobalsDetection::Unknown { .. }
        ));
    }
}

/// A direct merge ends at its semicolon; later declarations are not part of its expression.
#[test]
fn direct_merge_preserves_independent_declarations() {
    let directory = default_base_project(
        "import { defineConfig, mergeConfig } from 'vitest/config';\n\
         import base from './base';\n\
         export default mergeConfig(base, defineConfig({ test: { projects: ['./pkg'] } }));\n\
         export type ConfigLabel = string;",
        "import { defineProject, mergeConfig } from 'vitest/config';\n\
         import base from '../base';\n\
         export default mergeConfig(base, defineProject({ test: { name: 'pkg' } }));\n\
         export type ConfigLabel = string;",
    );

    let set = resolve_projects(directory.path());
    assert!(!set.has_unresolved_entries, "{:?}", set.diagnostics);
    assert_single_named_enabled(&set, "pkg");
}

/// A merge whose two inputs contribute no `test` object is not a comparison scope.
///
/// The effective Vitest test configuration is absent in that case, exactly as it is for an
/// ordinary config with no `test` object. One-sided scopes remain present, and their position
/// remains part of the conservative merge identity rather than being flattened speculatively.
#[test]
fn testless_merge_configs_are_absent_while_one_sided_scopes_remain() {
    let directory = tempfile::tempdir().unwrap();
    write_one_sided_scopes(directory.path());

    let scope = |package: &str| {
        resolved_config_test_scope(&directory.path().join(package).join("vitest.config.ts"))
            .expect("the merge shape is statically readable")
    };

    assert_eq!(
        scope("neither"),
        None,
        "two absent test objects must not synthesize a scope"
    );
    let base_only = scope("base-only");
    assert!(base_only.is_some(), "the base's test object must survive");
    assert_eq!(
        base_only,
        scope("base-only-same"),
        "identical one-sided scopes must compare"
    );
    assert_ne!(
        base_only,
        scope("base-only-different"),
        "a conflicting base scope must remain distinct"
    );
    assert!(
        scope("override-only").is_some(),
        "the override's test object must survive"
    );
}

/// Ordinary configs retain the established scope reader's compatibility surface.
#[test]
fn resolved_scope_delegates_non_merge_configs() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("vitest.config.ts");
    write(
        directory.path(),
        "vitest.config.ts",
        "export default defineConfig({ test: { environment: 'node' } as UserConfig['test'] });",
    );

    assert_eq!(
        resolved_config_test_scope(&path),
        crate::vitest_config::config_test_scope(&path),
        "the merge-aware entrypoint must not narrow ordinary config parsing"
    );
    assert!(resolved_config_test_scope(&path).unwrap().is_some());

    write(
        directory.path(),
        "vitest.config.ts",
        "import { mergeConfig } from 'vitest/config';\n\
         export default mergeConfig({ test: { environment: 'node' } }, { test: { environment: 'happy-dom' } });",
    );
    assert!(
        resolved_config_test_scope(&path).is_err(),
        "an unsupported merge must not fall through to the generic reader's first argument"
    );
}

/// Inspect the existing named-base parser facts before checking final project resolution.
fn assert_named_config_suffix(directory: &tempfile::TempDir, case: &str) {
    let base_source = fs::read_to_string(directory.path().join("base.ts")).unwrap();
    let base_original: Vec<char> = base_source.chars().collect();
    let base_masked = mask_non_code(&base_source).unwrap();
    let export = top_level_keyword_positions(&base_masked, "export")[0];
    let initializer =
        find_const_initializer(&base_masked, &base_original, "base", base_original.len())
            .unwrap_or_else(|| panic!("{case}: initializer missing"));
    assert!(
        suffixed_named_config_file_is_closed(
            &base_masked,
            &base_original,
            export,
            initializer.clone(),
        ),
        "{case}: the owned one-declaration base must be closed"
    );
    assert!(
        static_config_object_literal(&base_masked, &base_original, initializer.clone()).is_some(),
        "{case}: initializer {:?} must be readable",
        base_original[initializer].iter().collect::<String>()
    );
    assert!(
        named_config_literal(&base_masked, &base_original, "base").is_some(),
        "{case}: named literal must be readable"
    );

    let set = resolve_projects(directory.path());
    assert!(!set.has_unresolved_entries, "{case}: {:?}", set.diagnostics);
    assert_eq!(set.projects.len(), 1, "{case}: {set:?}");
    assert_single_named_enabled(&set, "pkg");
}

/// Resolve the shared root/package fixture for one default-export declaration.
fn default_const_outcome(declaration: &str) -> ProjectSet {
    let directory = default_base_project(
        "import { defineConfig, mergeConfig } from 'vitest/config';\n\
         import base from './base';\n\
         const rootConfig = mergeConfig(base, defineConfig({ test: { projects: ['./pkg'] } }));\n\
         export default rootConfig;",
        &format!(
            "import {{ defineProject, mergeConfig }} from 'vitest/config';\n\
             import base from '../base';\n\
             {declaration}\n\
             export default config;"
        ),
    );
    resolve_projects(directory.path())
}

/// Write the absent, equivalent and conflicting merge-scope fixtures.
fn write_one_sided_scopes(root: &Path) {
    for (package, base, override_body) in [
        (
            "neither",
            "export default { plugins: [] };",
            "{ resolve: {} }",
        ),
        (
            "base-only",
            "export default { test: { environment: 'node' } };",
            "{ resolve: {} }",
        ),
        (
            "base-only-same",
            "export default { test: { environment: 'node' } };",
            "{ resolve: {} }",
        ),
        (
            "base-only-different",
            "export default { test: { environment: 'happy-dom' } };",
            "{ resolve: {} }",
        ),
        (
            "override-only",
            "export default { plugins: [] };",
            "{ test: { environment: 'node' } }",
        ),
    ] {
        write(root, &format!("{package}/base.ts"), base);
        write(
            root,
            &format!("{package}/vitest.config.ts"),
            &format!(
                "import {{ mergeConfig }} from 'vitest/config';\n\
                 import base from './base';\n\
                 export default mergeConfig(base, {override_body});"
            ),
        );
    }
}
