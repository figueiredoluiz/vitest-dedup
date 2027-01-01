//! Existing path confinement 2 contracts, sharing the original fixtures.
use super::*;

/// A `mergeConfig` base imported from outside the root is not read: the root config's project
/// carries an unresolvable base, never the outside file's fields. The same chain inside the root,
/// written with a `..` that folds back, merges as before.
#[test]
fn merge_config_import_outside_the_root_is_refused_and_inside_is_kept() {
    let fixture = escape_fixture();
    write(
        &fixture.outside,
        "base.ts",
        "export default { test: { globals: true } };",
    );
    write(
        &fixture.root,
        "shared/base.ts",
        "export default { test: { globals: true } };",
    );
    let merged = |specifier: &str| {
        format!(
            "import {{ mergeConfig }} from 'vitest/config';\nimport base from '{specifier}';\nexport default mergeConfig(base, {{ test: {{ name: 'merged' }} }});"
        )
    };
    write(
        &fixture.root,
        "vitest.config.ts",
        &merged("../outside/base"),
    );
    let set = resolve_projects(&fixture.root);
    let reason = unknown_globals_reason(single_project(&set));
    assert!(
        reason.contains("mergeConfig base `../outside/base` resolves outside the analysis root"),
        "{reason}"
    );
    assert!(!reason.contains(&js_path(&fixture.root)), "{reason}");

    for specifier in [
        "./shared/base",
        "./shared/../shared/base",
        "./shared/base.ts",
    ] {
        write(&fixture.root, "vitest.config.ts", &merged(specifier));
        let set = resolve_projects(&fixture.root);
        assert_single_named_enabled(&set, "merged");
    }
}

/// The per-directory scope chain applies the same confinement to its `mergeConfig` bases.
#[test]
fn config_scope_merge_base_outside_the_root_is_an_error() {
    let fixture = escape_fixture();
    write(
        &fixture.outside,
        "base.ts",
        "export default { test: { environment: 'node' } };",
    );
    write(
        &fixture.root,
        "shared/base.ts",
        "export default { test: { environment: 'node' } };",
    );
    let merged = |specifier: &str| {
        format!(
            "import {{ mergeConfig }} from 'vitest/config';\nimport base from '{specifier}';\nexport default mergeConfig(base, {{ test: {{ name: 'merged' }} }});"
        )
    };
    let config = fixture.root.join("pkg/vitest.config.ts");
    write(
        &fixture.root,
        "pkg/vitest.config.ts",
        &merged("../../outside/base"),
    );
    let outcome = resolved_config_test_scope_within(&fixture.root, &config);
    assert!(
        outcome
            .as_ref()
            .is_err_and(|reason| reason.contains("outside the analysis root")),
        "{outcome:?}"
    );
    write(
        &fixture.root,
        "pkg/vitest.config.ts",
        &merged("../shared/../shared/base"),
    );
    let outcome = resolved_config_test_scope_within(&fixture.root, &config);
    assert!(outcome.is_ok_and(|scope| scope.is_some()));
}

/// An inline project's `root`/`dir` that leaves the root is refused as an unreadable project; one
/// that folds back inside, or is absolute but inside, scopes the project as before.
#[test]
fn project_root_or_dir_outside_the_root_is_refused_and_inside_is_kept() {
    let fixture = escape_fixture();
    write(&fixture.root, "pkg/src/a.test.ts", "");
    let absolute_outside = js_path(&fixture.outside_spelled);
    let absolute_inside = js_path(&fixture.root_spelled.join("pkg"));
    for key in ["root", "dir"] {
        for declared in [
            "../outside".to_owned(),
            absolute_outside.clone(),
            "./pkg/../../outside".to_owned(),
            "../missing".to_owned(),
        ] {
            write(
                &fixture.root,
                "vitest.config.ts",
                &format!(
                    "export default {{ test: {{ projects: [{{ test: {{ name: 'p', {key}: '{declared}' }} }}] }} }};"
                ),
            );
            let set = resolve_projects(&fixture.root);
            let project = single_project(&set);
            assert!(
                unknown_globals_reason(project).contains("outside the analysis root"),
                "{key}: {declared}"
            );
            assert!(matches!(project.include, GlobPatterns::Unknown { .. }));
        }
        for declared in ["./pkg", "./pkg/../pkg", absolute_inside.as_str()] {
            write(
                &fixture.root,
                "vitest.config.ts",
                &format!(
                    "export default {{ test: {{ projects: [{{ test: {{ name: 'p', {key}: '{declared}', include: ['src/*.test.ts'] }} }}] }} }};"
                ),
            );
            let set = resolve_projects(&fixture.root);
            let project = single_project(&set);
            assert_file_match(
                project,
                &fixture.root.join("pkg/src/a.test.ts"),
                FileMatch::Yes,
                "an inside directory scopes the project",
            );
        }
    }
}

/// A `root` through a symlink is judged by its target.
#[test]
#[cfg_attr(windows, ignore = "requires permission to create directory symlinks")]
fn project_root_through_a_symlink_is_judged_by_its_target() {
    let fixture = escape_fixture();
    write(&fixture.root, "pkg/src/a.test.ts", "");
    assert!(crate::confine::try_symlink(
        &fixture.outside,
        &fixture.root.join("escape")
    ));
    assert!(crate::confine::try_symlink(
        &fixture.root.join("pkg"),
        &fixture.root.join("alias")
    ));
    write(
        &fixture.root,
        "vitest.config.ts",
        "export default { test: { projects: [{ test: { name: 'p', root: './escape' } }] } };",
    );
    let set = resolve_projects(&fixture.root);
    assert!(unknown_globals_reason(single_project(&set)).contains("outside the analysis root"));
    write(
        &fixture.root,
        "vitest.config.ts",
        "export default { test: { projects: [{ test: { name: 'p', root: './alias', include: ['src/*.test.ts'] } }] } };",
    );
    let set = resolve_projects(&fixture.root);
    assert_file_match(
        single_project(&set),
        &fixture.root.join("pkg/src/a.test.ts"),
        FileMatch::Yes,
        "an inside symlink resolves to its target",
    );
}
