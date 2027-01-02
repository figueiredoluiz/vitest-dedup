//! Existing project governance 2 contracts, sharing the original fixtures.
use super::*;

/// Verify an inline entry whose test value is unreadable resolves to an all unknown
/// project.
#[test]
fn an_inline_entry_whose_test_value_is_unreadable_resolves_to_an_all_unknown_project() {
    // The entry still exists -- it is a project, it just cannot be described -- so it is kept
    // as a `Project` with every field `Unknown` rather than dropped. Dropping it would let a
    // file it scopes resolve to `NotIncluded`.
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        "export default defineConfig({ test: { globals: true, projects: [{ test: sharedTest }] } });",
    );
    let set = resolve_projects(directory.path());
    let project = single_project(&set);
    assert_eq!(project.name, None);
    match &project.globals {
        GlobalsDetection::Unknown { reason } => assert!(
            reason.contains("sets `test` to something this scan cannot read"),
            "{reason}"
        ),
        other => panic!("expected Unknown globals, got {other:?}"),
    }
    assert!(matches!(project.include, GlobPatterns::Unknown { .. }));
    assert!(matches!(
        set.governing_project(&directory.path().join("src/a.test.ts")),
        ProjectGovernance::Unknown { .. }
    ));
}

/// Verify a bare identifier projects entry is reported rather than skipped.
#[test]
fn a_bare_identifier_projects_entry_is_reported_rather_than_skipped() {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        "export default defineConfig({ test: { projects: [baseProject] } });",
    );
    let set = resolve_projects(directory.path());
    assert_unresolved_with_diagnostic(&set, "neither a string literal nor an inline object");
}

/// Verify a negated projects glob is recorded as unresolved rather than matched literally.
#[test]
fn a_negated_projects_glob_is_recorded_as_unresolved_rather_than_matched_literally() {
    // `'!packages/private'` needs cross-entry set-difference semantics this scan does not
    // implement. Treating it as an ordinary path would make it match nothing and look
    // harmless; it has to set `has_unresolved_entries` so the first entry's resolved project
    // cannot be trusted as the last word on a file either.
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "packages/a/vitest.config.ts",
        "export default defineConfig({ test: { globals: true } });",
    );
    write(
        directory.path(),
        "vitest.config.ts",
        "export default defineConfig({ test: { projects: ['packages/*', '!packages/private'] } });",
    );
    let set = resolve_projects(directory.path());
    assert_eq!(set.projects.len(), 1);
    assert!(set.has_unresolved_entries);
    assert!(
        set.diagnostics
            .iter()
            .any(|note| note.contains("glob negation")),
        "{:?}",
        set.diagnostics
    );
}

// --- Resolving a `test.projects` string entry onto the filesystem ---------------------------

/// Verify a directory entry resolves through that directorys own config file.
#[test]
fn a_directory_entry_resolves_through_that_directorys_own_config_file() {
    // `'packages/a'` names a directory, not a file: the scan has to find that directory's own
    // `vitest.config.*`, resolve globs relative to it, and -- because that file has no `test`
    // key -- fall back to Vitest's documented defaults rather than to `Unknown`.
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "packages/a/vitest.config.ts",
        "export default defineConfig({ plugins: [] });",
    );
    write(
        directory.path(),
        "vitest.config.ts",
        "export default defineConfig({ test: { projects: ['packages/a'] } });",
    );
    let set = resolve_projects(directory.path());
    let project = single_project(&set);
    assert_eq!(project.base_dir, directory.path().join("packages/a"));
    assert_eq!(
        project.config_path,
        Some(directory.path().join("packages/a/vitest.config.ts"))
    );
    assert!(matches!(project.globals, GlobalsDetection::Disabled { .. }));
    assert_eq!(project.include, owned(DEFAULT_INCLUDE_GLOBS));
    assert_eq!(project.exclude, owned(DEFAULT_EXCLUDE_GLOBS));
    assert_eq!(project.include_source, GlobPatterns::Known(Vec::new()));
    assert_eq!(
        project.benchmark_include,
        owned(DEFAULT_BENCHMARK_INCLUDE_GLOBS)
    );
    assert_eq!(
        project.benchmark_exclude,
        owned(DEFAULT_BENCHMARK_EXCLUDE_GLOBS)
    );
    assert_eq!(
        project.benchmark_include_source,
        GlobPatterns::Known(Vec::new())
    );
    assert!(matches!(
        set.governing_project(&directory.path().join("packages/a/x.test.ts")),
        ProjectGovernance::Governed(_)
    ));
}

/// Verify a double star glob entry resolves the config files it matches.
#[test]
fn a_double_star_glob_entry_resolves_the_config_files_it_matches() {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "packages/a/nested/vitest.config.ts",
        "export default defineConfig({ test: { globals: true, include: ['**/*.test.ts'] } });",
    );
    write(
        directory.path(),
        "vitest.config.ts",
        "export default defineConfig({ test: { projects: ['packages/**/vitest.config.ts'] } });",
    );
    let set = resolve_projects(directory.path());
    assert_eq!(set.projects.len(), 1, "{:?}", set.diagnostics);
    assert_eq!(
        set.projects[0].config_path,
        Some(directory.path().join("packages/a/nested/vitest.config.ts"))
    );
    assert!(matches!(
        set.projects[0].globals,
        GlobalsDetection::Enabled { .. }
    ));
}

/// Verify a glob entry whose leading directory does not exist matches nothing.
#[test]
fn a_glob_entry_whose_leading_directory_does_not_exist_matches_nothing() {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        "export default defineConfig({ test: { projects: ['missing/*'] } });",
    );
    let set = resolve_projects(directory.path());
    assert_unresolved_with_diagnostic(&set, "matched no project configuration file");
}

/// Verify a symlink matched by a glob entry does not become a second project.
#[cfg_attr(windows, ignore = "requires permission to create directory symlinks")]
#[test]
fn a_symlink_matched_by_a_glob_entry_does_not_become_a_second_project() {
    // Links are not followed, so a symlinked package directory is neither a file nor a
    // directory as far as the walk is concerned. Counting it would resolve the same config
    // file twice and give one project two `declared_at` positions.
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "packages/real/vitest.config.ts",
        "export default defineConfig({ test: { globals: true } });",
    );
    assert!(crate::confine::try_symlink(
        &directory.path().join("packages/real"),
        &directory.path().join("packages/link"),
    ));
    write(
        directory.path(),
        "vitest.config.ts",
        "export default defineConfig({ test: { projects: ['packages/*'] } });",
    );
    let set = resolve_projects(directory.path());
    assert_eq!(set.projects.len(), 1, "{:?}", set.projects);
    assert_eq!(
        set.projects[0].config_path,
        Some(directory.path().join("packages/real/vitest.config.ts"))
    );
}
