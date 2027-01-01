//! Existing project calls contracts, sharing the original fixtures.
use super::*;

/// B3: `test.projects: glob.sync('<literal>')` through one const hop -- the exact shape a
/// large React monorepo's root config uses. 575 of 575 files undetermined before it.
#[test]
fn glob_sync_literal_project_list_through_a_const_resolves() {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        "import { glob } from 'glob'\nconst entries = glob.sync('./packages/*/vitest.config.ts')\nexport default defineConfig({ test: { projects: entries } });",
    );
    write(
        directory.path(),
        "packages/alpha/vitest.config.ts",
        "export default defineConfig({ test: { globals: true } });",
    );
    write(
        directory.path(),
        "packages/beta/vitest.config.ts",
        "export default defineConfig({ test: {} });",
    );
    let set = resolve_projects(directory.path());
    assert!(!set.has_unresolved_entries, "{:?}", set.diagnostics);
    assert_eq!(set.projects.len(), 2);
    let globals: Vec<_> = set
        .projects
        .iter()
        .map(|project| matches!(project.globals, GlobalsDetection::Enabled { .. }))
        .collect();
    assert!(globals.contains(&true), "alpha's globals: {globals:?}");
    assert!(globals.contains(&false), "beta's default: {globals:?}");
}

/// The direct spelling -- no const hop.
#[test]
fn glob_sync_literal_project_list_written_directly_resolves() {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        "import { glob } from 'glob'\nexport default defineConfig({ test: { projects: glob.sync('./pkgs/*/vitest.config.ts') } });",
    );
    write(
        directory.path(),
        "pkgs/one/vitest.config.ts",
        "export default defineConfig({ test: { globals: true } });",
    );
    let set = resolve_projects(directory.path());
    assert!(!set.has_unresolved_entries, "{:?}", set.diagnostics);
    assert_eq!(set.projects.len(), 1);
    assert!(matches!(
        set.projects[0].globals,
        GlobalsDetection::Enabled { .. }
    ));
}

/// A `glob` that is NOT the package's (no import, or a different specifier) refuses exactly
/// as before -- the verified-import check is load-bearing, not decorative.
#[test]
fn glob_sync_with_an_unverified_glob_identifier_stays_unresolved() {
    for (label, header) in [
        ("no import at all", ""),
        (
            "imported from elsewhere",
            "import { glob } from './my-glob-thing'\n",
        ),
    ] {
        let directory = tempfile::tempdir().unwrap();
        write(
            directory.path(),
            "vitest.config.ts",
            &format!(
                "{header}const entries = glob.sync('./x/*/vitest.config.ts')\nexport default defineConfig({{ test: {{ projects: entries }} }});"
            ),
        );
        let set = resolve_projects(directory.path());
        assert!(
            set.has_unresolved_entries,
            "{label}: an unverified glob must refuse, not resolve"
        );
    }
}

/// A non-literal pattern is a runtime value; refused.
#[test]
fn glob_sync_with_a_variable_pattern_stays_unresolved() {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        "import { glob } from 'glob'\nimport { pattern } from './patterns'\nexport default defineConfig({ test: { projects: glob.sync(pattern) } });",
    );
    let set = resolve_projects(directory.path());
    assert!(set.has_unresolved_entries);
}

/// Omitted fields inherit from an imported merge base; scalars retain their provenance.
#[test]
fn merge_config_with_an_imported_base_merges_like_extends() {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "internal/preset.ts",
        "import { defineConfig } from 'vitest/config'\nexport default defineConfig({ test: { globals: true, include: ['src/**/*.{test,spec}.ts'] } });",
    );
    write(
        directory.path(),
        "packages/state/vitest.config.ts",
        "import { mergeConfig } from 'vitest/config'\nimport base from '../../internal/preset'\nexport default mergeConfig(base, { test: { environment: 'node' } });",
    );
    write(
        directory.path(),
        "vitest.config.ts",
        "export default defineConfig({ test: { projects: ['./packages/state'] } });",
    );
    let set = resolve_projects(directory.path());
    assert!(!set.has_unresolved_entries, "{:?}", set.diagnostics);
    assert_eq!(set.projects.len(), 1);
    // The base's globals: true survives a merge whose overrides do not mention it.
    assert!(
        matches!(set.projects[0].globals, GlobalsDetection::Enabled { .. }),
        "actual: {:?}",
        set.projects[0].globals
    );
}

/// The overrides may arrive wrapped in a verified `defineProject(...)`.
#[test]
fn merge_config_with_define_project_wrapped_overrides_resolves() {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "root.ts",
        "export default defineConfig({ test: { globals: true } });",
    );
    write(
        directory.path(),
        "pkg/vitest.config.ts",
        "import { defineProject, mergeConfig } from 'vitest/config'\nimport root from '../root'\nexport default mergeConfig(root, defineProject({ test: { typecheck: { tsconfig: './tsconfig.json' } } }));",
    );
    write(
        directory.path(),
        "vitest.config.ts",
        "export default defineConfig({ test: { projects: ['./pkg'] } });",
    );
    let set = resolve_projects(directory.path());
    assert!(!set.has_unresolved_entries, "{:?}", set.diagnostics);
    assert!(matches!(
        single_project(&set).globals,
        GlobalsDetection::Enabled { .. }
    ));
}

/// A merged nested config contributes both sides to the cross-file comparison scope.
///
/// This is the unit-level contract behind the recall fixture: accepting the observed
/// `as object` suffix must not erase a differing base or turn an unresolved package import
/// into a comparable scope.
#[test]
fn merge_config_cast_scopes_preserve_differences_and_uncertainty() {
    let directory = tempfile::tempdir().unwrap();
    write_cast_scope_fixtures(directory.path());

    let scope = |package: &str| {
        resolved_config_test_scope(&directory.path().join(package).join("vitest.config.ts"))
    };
    let a = scope("a").expect("the observed cast form is static");
    assert_eq!(a, scope("same").unwrap(), "identical chains compare");
    assert_ne!(a, scope("b").unwrap(), "a differing base stays distinct");

    write(
        directory.path(),
        "dynamic/vitest.config.ts",
        "import { mergeConfig } from 'vitest/config';\n\
         import base from '@scope/runtime-config';\n\
         export default mergeConfig(base, { test: { environment: 'node' } }) as object;",
    );
    assert!(
        scope("dynamic").is_err(),
        "an imported package is not a statically resolved base"
    );

    write(
        directory.path(),
        "other-cast/base.ts",
        "export default { test: { environment: 'node' } };",
    );
    write(
        directory.path(),
        "other-cast/vitest.config.ts",
        "import { mergeConfig } from 'vitest/config';\n\
         import base from './base';\n\
         export default mergeConfig(base, { test: {} }) as UserConfig;",
    );
    assert!(
        scope("other-cast").is_err(),
        "the narrow assertion reader must not grow into a partial TypeScript parser"
    );
}

/// Write equal and conflicting base scopes under the same supported cast.
fn write_cast_scope_fixtures(root: &Path) {
    for package in ["a", "b", "same"] {
        write(
            root,
            &format!("{package}/base.ts"),
            "export default { test: { environment: 'node' } };",
        );
        write(
            root,
            &format!("{package}/vitest.config.ts"),
            "import { defineConfig, mergeConfig } from 'vitest/config';\n\
             import base from './base.js';\n\
             export default mergeConfig(base, defineConfig({ test: { setupFiles: ['./setup.ts'] } })) as object;",
        );
    }
    write(
        root,
        "b/base.ts",
        "export default { test: { environment: 'happy-dom' } };",
    );
}
