//! Existing literals contracts, sharing the original fixtures.
use super::*;

/// Verify no config at all is not unresolved.
#[test]
fn no_config_at_all_is_not_unresolved() {
    // Case (1): nothing was missed here -- there is no Vitest config at all, so there is no
    // `test.projects`/workspace entry to have failed to resolve. `has_unresolved_entries`
    // must stay false, or every file in an ordinary config-less repository would resolve to
    // `ProjectGovernance::Unknown` instead of `NotIncluded`, and a caller that fails closed on
    // `Unknown` (as `ProjectSet::governed_globals_for` callers must) would wrongly treat every
    // such file as incomplete.
    let directory = tempfile::tempdir().unwrap();
    let set = resolve_projects(directory.path());
    assert!(set.projects.is_empty());
    assert!(!set.has_unresolved_entries);
    assert!(!set.config_found);
    let file = directory.path().join("thing.test.ts");
    assert_eq!(set.governing_project(&file), ProjectGovernance::NotIncluded);
}

/// Verify single project repo resolves like detect globals.
#[test]
fn single_project_repo_resolves_like_detect_globals() {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        "export default defineConfig({ test: { globals: true, include: ['src/**/*.test.ts'] } });",
    );
    let set = resolve_projects(directory.path());
    assert!(matches!(
        single_project(&set).globals,
        GlobalsDetection::Enabled { .. }
    ));
    assert_eq!(
        set.projects[0].include,
        GlobPatterns::Known(vec!["src/**/*.test.ts".to_owned()])
    );

    let file = directory.path().join("src/a.test.ts");
    match set.governing_project(&file) {
        ProjectGovernance::Governed(project) => {
            assert!(matches!(project.globals, GlobalsDetection::Enabled { .. }))
        }
        other => panic!("expected Governed, got {other:?}"),
    }
}

/// Verify inline projects extending root inherit its globals.
#[test]
fn inline_projects_extending_root_inherit_its_globals() {
    // The real shape of a public Vue framework: root sets `globals: true`, each inline project sets
    // `extends: true` explicitly and only overrides `include`/`name`.
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        r#"export default defineConfig({
            test: {
                globals: true,
                projects: [
                    { extends: true, test: { name: 'unit', include: ['packages/a/**/*.test.ts'] } },
                    { extends: true, test: { name: 'jsdom', include: ['packages/b/**/*.test.ts'], environment: 'jsdom' } },
                ],
            },
        });"#,
    );
    let set = resolve_projects(directory.path());
    assert_eq!(set.projects.len(), 2);
    for project in &set.projects {
        assert!(
            matches!(project.globals, GlobalsDetection::Enabled { .. }),
            "{:?} should inherit the root's globals: true, got {:?}",
            project.name,
            project.globals
        );
    }
    assert_eq!(set.projects[0].name.as_deref(), Some("unit"));
    assert_eq!(set.projects[1].name.as_deref(), Some("jsdom"));
}

/// Verify extends false diverges from the root.
#[test]
fn extends_false_diverges_from_the_root() {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        r#"export default defineConfig({
            test: {
                globals: true,
                projects: [
                    { extends: false, test: { name: 'isolated' } },
                ],
            },
        });"#,
    );
    let set = resolve_projects(directory.path());
    assert_eq!(set.projects.len(), 1);
    // `extends: false` means Vitest's own default (`globals: false`) applies, not the root's
    // `globals: true` -- the whole point of resolving configuration per project.
    assert!(matches!(
        set.projects[0].globals,
        GlobalsDetection::Disabled { .. }
    ));
}

/// Verify extends by self referencing string path inherits like extends true.
#[test]
fn extends_by_self_referencing_string_path_inherits_like_extends_true() {
    // A real observed shape: `extends: './vitest.config.ts'` pointing back at the very file the
    // entry is declared in.
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        r#"export default defineConfig({
            test: {
                globals: true,
                projects: [
                    { extends: './vitest.config.ts', test: { name: 'browser' } },
                ],
            },
        });"#,
    );
    let set = resolve_projects(directory.path());
    assert!(matches!(
        single_project(&set).globals,
        GlobalsDetection::Enabled { .. }
    ));
}

/// Verify projects referencing separate config files are resolved independently.
#[test]
fn projects_referencing_separate_config_files_are_resolved_independently() {
    // A real observed shape: a directory glob (`packages/*`) plus an explicit file path.
    let directory = tempfile::tempdir().unwrap();
    write_independent_projects(directory.path());

    let set = resolve_projects(directory.path());
    assert_eq!(set.projects.len(), 3, "{:#?}", set.projects);
    let by_config: std::collections::BTreeMap<_, _> = set
        .projects
        .iter()
        .map(|project| {
            (
                project
                    .config_path
                    .as_ref()
                    .unwrap()
                    .file_name()
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .to_owned(),
                project.globals.clone(),
            )
        })
        .collect();
    assert!(matches!(
        by_config.get("vitest.compile.config.ts"),
        Some(GlobalsDetection::Enabled { .. })
    ));
    // Independent files never inherit from the root or each other.
    let a = directory.path().join("packages/a/x.test.ts");
    let b = directory.path().join("packages/b/y.test.ts");
    assert!(matches!(
        set.governing_project(&a),
        ProjectGovernance::Governed(p) if matches!(p.globals, GlobalsDetection::Enabled { .. })
    ));
    assert!(matches!(
        set.governing_project(&b),
        ProjectGovernance::Governed(p) if matches!(p.globals, GlobalsDetection::Disabled { .. })
    ));
}

/// Verify workspace file alongside a root config is used instead of it.
#[test]
fn workspace_file_alongside_a_root_config_is_used_instead_of_it() {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        "export default { test: { globals: true } };",
    );
    write(
        directory.path(),
        "vitest.workspace.ts",
        r#"export default [
            { test: { name: 'a', globals: true, include: ['a/**/*.test.ts'] } },
            { test: { name: 'b', include: ['b/**/*.test.ts'] } },
        ];"#,
    );

    let set = resolve_projects(directory.path());
    assert_eq!(set.projects.len(), 2);
    assert_eq!(set.projects[0].name.as_deref(), Some("a"));
    assert!(matches!(
        set.projects[0].globals,
        GlobalsDetection::Enabled { .. }
    ));
    // The second entry does not set `globals` itself and a workspace entry has no root `test`
    // object to inherit from -- must not silently borrow the sibling root config's `true`.
    assert!(matches!(
        set.projects[1].globals,
        GlobalsDetection::Unknown { .. }
    ));
}

/// Verify a file matching two projects is governed by the last declared one.
#[test]
fn a_file_matching_two_projects_is_governed_by_the_last_declared_one() {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        r#"export default defineConfig({
            test: {
                projects: [
                    { test: { name: 'first', globals: true, include: ['shared/**/*.test.ts'] } },
                    { test: { name: 'second', globals: false, include: ['shared/**/*.test.ts'] } },
                ],
            },
        });"#,
    );
    let set = resolve_projects(directory.path());
    let file = directory.path().join("shared/a.test.ts");
    match set.governing_project(&file) {
        ProjectGovernance::Governed(project) => {
            assert_eq!(project.name.as_deref(), Some("second"));
            assert!(matches!(project.globals, GlobalsDetection::Disabled { .. }));
        }
        other => panic!("expected Governed(second), got {other:?}"),
    }
}

/// Verify a file matching no project is not included.
#[test]
fn a_file_matching_no_project_is_not_included() {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        r#"export default defineConfig({
            test: {
                projects: [
                    { test: { name: 'only', include: ['only/**/*.test.ts'] } },
                ],
            },
        });"#,
    );
    let set = resolve_projects(directory.path());
    let file = directory.path().join("elsewhere/a.test.ts");
    assert_eq!(set.governing_project(&file), ProjectGovernance::NotIncluded);
}

/// Write root, package and explicit-file configs with conflicting globals.
fn write_independent_projects(root: &Path) {
    write(
        root,
        "vitest.config.ts",
        r#"export default defineConfig({
            test: { projects: ['packages/*', './vitest.compile.config.ts'] },
        });"#,
    );
    write(
        root,
        "packages/a/vitest.config.ts",
        "export default { test: { globals: true } };",
    );
    write(
        root,
        "packages/b/vitest.config.ts",
        "export default { test: { globals: false } };",
    );
    write(
        root,
        "vitest.compile.config.ts",
        "export default { test: { globals: true, include: ['compile/**/*.test.ts'] } };",
    );
}
