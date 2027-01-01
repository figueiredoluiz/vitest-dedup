//! Existing config exports 2 contracts, sharing the original fixtures.
use super::*;

/// TypeScript resolves source files behind the runtime extension used by ESM imports.
#[test]
fn merge_config_bases_follow_typescript_source_extensions() {
    let directory = tempfile::tempdir().unwrap();
    for (runtime_extension, source_extension) in [("js", "ts"), ("mjs", "mts"), ("cjs", "cts")] {
        let package = format!("{runtime_extension}-base");
        write(
            directory.path(),
            &format!("{package}/base.{source_extension}"),
            "export default { test: { environment: 'node' } };",
        );
        write(
            directory.path(),
            &format!("{package}/vitest.config.ts"),
            &format!(
                "import {{ mergeConfig }} from 'vitest/config';\n\
                 import base from './base.{runtime_extension}';\n\
                 export default mergeConfig(base, {{ test: {{ globals: true }} }});"
            ),
        );
        assert!(
            resolved_config_test_scope(&directory.path().join(package).join("vitest.config.ts"))
                .is_ok(),
            "a .{runtime_extension} import must find its .{source_extension} source"
        );
    }
}

/// An override that sets globals itself WINS over the base -- mergeConfig's scalar rule.
#[test]
fn merge_config_overrides_win_scalars_over_the_base() {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "preset.ts",
        "export default defineConfig({ test: { globals: false } });",
    );
    write(
        directory.path(),
        "pkg/vitest.config.ts",
        "import { mergeConfig } from 'vitest/config'\nimport base from '../preset'\nexport default mergeConfig(base, { test: { globals: true } });",
    );
    write(
        directory.path(),
        "vitest.config.ts",
        "export default defineConfig({ test: { projects: ['./pkg'] } });",
    );
    let set = resolve_projects(directory.path());
    assert!(matches!(
        single_project(&set).globals,
        GlobalsDetection::Enabled { .. }
    ));
}

/// Verify root merge config resolves merged fields and projects.
#[test]
fn root_merge_config_resolves_merged_fields_and_projects() {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "base.ts",
        "export default { test: { globals: false, include: ['base/**'] } };",
    );
    write(
        directory.path(),
        "vitest.config.ts",
        "import { mergeConfig } from 'vitest/config'\nimport base from './base'\nexport default mergeConfig(base, { test: { globals: true, projects: [{ test: { name: 'child' } }] } });",
    );

    let set = resolve_projects(directory.path());
    let project = single_project(&set);
    assert_eq!(project.name.as_deref(), Some("child"));
    assert!(matches!(project.globals, GlobalsDetection::Enabled { .. }));
    assert_eq!(project.include, owned(&["base/**"]));

    write(
        directory.path(),
        "vitest.config.ts",
        "import { mergeConfig } from 'vitest/config'\nimport base from './base'\nexport default mergeConfig(base, { test: { globals: true } });",
    );
    let set = resolve_projects(directory.path());
    let project = single_project(&set);
    assert!(matches!(project.globals, GlobalsDetection::Enabled { .. }));
    assert_eq!(project.include, owned(&["base/**"]));
}

/// Verify unreadable existing merge base keeps overrides and marks arrays unknown.
#[test]
fn unreadable_existing_merge_base_keeps_overrides_and_marks_arrays_unknown() {
    let directory = tempfile::tempdir().unwrap();
    write(directory.path(), "base.ts", "export default makeConfig();");
    write(
        directory.path(),
        "pkg/vitest.config.ts",
        "import { mergeConfig } from 'vitest/config'\nimport base from '../base'\nexport default mergeConfig(base, { test: { globals: true, include: ['own/**'] } });",
    );
    write(
        directory.path(),
        "vitest.config.ts",
        "export default { test: { projects: ['./pkg'] } };",
    );

    let set = resolve_projects(directory.path());
    assert_eq!(set.projects.len(), 1, "{set:?}");
    assert!(matches!(
        set.projects[0].globals,
        GlobalsDetection::Enabled { .. }
    ));
    assert!(matches!(
        set.projects[0].include,
        GlobPatterns::Unknown { .. }
    ));
}

/// Unresolved imports keep explicit scalar overrides but leave discovery arrays unknown.
#[test]
fn merge_config_with_an_unresolvable_base_uses_own_fields_only() {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "pkg/vitest.config.ts",
        "import { mergeConfig } from 'vitest/config'\nimport base from '@scope/shared-config'\nexport default mergeConfig(base, { test: { globals: true } });",
    );
    write(
        directory.path(),
        "vitest.config.ts",
        "export default defineConfig({ test: { projects: ['./pkg'] } });",
    );
    let set = resolve_projects(directory.path());
    assert!(
        !set.has_unresolved_entries,
        "the project itself is readable: {:?}",
        set.diagnostics
    );
    assert!(matches!(
        single_project(&set).globals,
        GlobalsDetection::Enabled { .. }
    ));
}
