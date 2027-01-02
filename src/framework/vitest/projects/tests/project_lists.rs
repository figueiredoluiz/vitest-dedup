//! Existing project lists contracts, sharing the original fixtures.
use super::*;

/// Verify self referencing project entry reads the configs own fields without looping.
#[test]
fn self_referencing_project_entry_reads_the_configs_own_fields_without_looping() {
    // A real observed shape: the root config lists its own file among `test.projects`.
    //
    // CHANGED. This used to assert `Unknown`, on the reasoning that re-reading the file finds
    // the same nested `test.projects` and must not loop. The no-loop half is right and is
    // still asserted below; the `Unknown` half was over-broad, and it cost that project 102 of its
    // 104 files an undetermined globals mode on the pinned corpus. Nothing follows a nested
    // `projects` list, so reading the file's OTHER `test` fields cannot loop -- and those
    // fields are exactly what Vitest means by listing your own config as a project.
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        r#"export default defineConfig({
            test: {
                name: 'unit',
                projects: ['vitest.config.ts'],
            },
        });"#,
    );
    let set = resolve_projects(directory.path());
    // The no-loop assertion: one entry in, one project out.
    assert_eq!(set.projects.len(), 1);
    // The fields came through -- `name` is the proof the object was read at all.
    assert_eq!(set.projects[0].name.as_deref(), Some("unit"));
    // And the answer is the config's own: it sets no `globals`, so Vitest's default applies.
    // `Unknown` here would be refusing to read a value that is written down.
    assert!(
        matches!(set.projects[0].globals, GlobalsDetection::Disabled { .. }),
        "a self-referencing entry's globals is its own config's: {:?}",
        set.projects[0].globals
    );
    assert!(
        !set.has_unresolved_entries,
        "the entry resolved, so nothing about this map is unresolved"
    );
}

/// Verify awaited factory call entry is read as an inline project.
#[test]
fn awaited_factory_call_entry_is_read_as_an_inline_project() {
    // A real observed shape: `await defineVitestProject({ test: { ... } })` as an array element.
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        r#"export default defineConfig({
            test: {
                projects: [
                    await defineVitestProject({ test: { name: 'nuxt', globals: true } }),
                ],
            },
        });"#,
    );
    let set = resolve_projects(directory.path());
    assert_eq!(set.projects.len(), 1);
    assert_eq!(set.projects[0].name.as_deref(), Some("nuxt"));
    assert!(matches!(
        set.projects[0].globals,
        GlobalsDetection::Enabled { .. }
    ));
}

/// Verify truncates rather than resolving an unbounded number of projects.
#[test]
fn truncates_rather_than_resolving_an_unbounded_number_of_projects() {
    let directory = tempfile::tempdir().unwrap();
    let mut entries = String::new();
    for i in 0..(MAX_PROJECTS + 5) {
        entries.push_str(&format!("{{ test: {{ name: 'p{i}' }} }},\n"));
    }
    write(
        directory.path(),
        "vitest.config.ts",
        &format!("export default defineConfig({{ test: {{ projects: [{entries}] }} }});"),
    );
    let set = resolve_projects(directory.path());
    assert!(set.projects.len() <= MAX_PROJECTS);
    assert!(set.truncated);
    assert!(set.has_unresolved_entries);
}

// -- `includeSource` (docs/vitest-surface.md, "In-source testing") ------------------------

/// Verify include source defaults to a known empty list when absent.
#[test]
fn include_source_defaults_to_a_known_empty_list_when_absent() {
    // Vitest's own default is `[]`, not "unknown" -- an ordinary project that never mentions
    // in-source testing must resolve to a confident empty answer, not an uncertain one.
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        "export default defineConfig({ test: { globals: true } });",
    );
    let set = resolve_projects(directory.path());
    assert_eq!(set.projects.len(), 1);
    assert_eq!(set.projects[0].include_source, GlobPatterns::Known(vec![]));
}

/// Verify include source parses an explicit glob list.
#[test]
fn include_source_parses_an_explicit_glob_list() {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        r#"export default defineConfig({
            test: { includeSource: ['src/**/*.ts', 'lib/**/*.js'] },
        });"#,
    );
    let set = resolve_projects(directory.path());
    assert_eq!(
        set.projects[0].include_source,
        GlobPatterns::Known(vec!["src/**/*.ts".to_owned(), "lib/**/*.js".to_owned()])
    );
}

/// Verify include source is inherited through extends true but not extends false.
#[test]
fn include_source_is_inherited_through_extends_true_but_not_extends_false() {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        r#"export default defineConfig({
            test: {
                includeSource: ['src/**/*.ts'],
                projects: [
                    { extends: true, test: { name: 'inherits' } },
                    { extends: false, test: { name: 'diverges' } },
                ],
            },
        });"#,
    );
    let set = resolve_projects(directory.path());
    assert_eq!(set.projects.len(), 2);
    assert_eq!(
        set.projects[0].include_source,
        GlobPatterns::Known(vec!["src/**/*.ts".to_owned()]),
        "extends: true should inherit the root's includeSource"
    );
    // `extends: false` falls back to Vitest's own default (`[]`), not the root's value --
    // the same rule per-project resolution already establishes for
    // `globals`/`include`/`exclude`.
    assert_eq!(
        set.projects[1].include_source,
        GlobPatterns::Known(vec![]),
        "extends: false should not inherit the root's includeSource"
    );
}

/// Verify unresolvable include source value resolves to unknown not a guess.
#[test]
fn unresolvable_include_source_value_resolves_to_unknown_not_a_guess() {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        "export default defineConfig({ test: { includeSource: someHelper() } });",
    );
    let set = resolve_projects(directory.path());
    assert_eq!(set.projects.len(), 1);
    assert!(matches!(
        set.projects[0].include_source,
        GlobPatterns::Unknown { .. }
    ));
}

// -- `benchmark.*` discovery -------------------------------------------------------------

/// Verify benchmark discovery fields use vitest defaults when absent.
#[test]
fn benchmark_discovery_fields_use_vitest_defaults_when_absent() {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        "export default defineConfig({ test: { globals: true } });",
    );
    let set = resolve_projects(directory.path());
    let project = &set.projects[0];
    assert_eq!(project.benchmark_include, default_benchmark_include());
    assert_eq!(project.benchmark_exclude, default_benchmark_exclude());
    assert_eq!(
        project.benchmark_include_source,
        GlobPatterns::Known(vec![])
    );
}

/// Verify benchmark discovery fields parse literal arrays and expand extglobs.
#[test]
fn benchmark_discovery_fields_parse_literal_arrays_and_expand_extglobs() {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        r#"export default defineConfig({
            test: {
                benchmark: {
                    include: ['perf/**/*.?(c|m)ts'],
                    exclude: ['perf/generated/**'],
                    includeSource: ['src/perf/**/*.ts'],
                },
            },
        });"#,
    );
    let set = resolve_projects(directory.path());
    let project = &set.projects[0];
    assert_eq!(
        project.benchmark_include,
        GlobPatterns::Known(vec![
            "perf/**/*.ts".to_owned(),
            "perf/**/*.cts".to_owned(),
            "perf/**/*.mts".to_owned(),
        ])
    );
    assert_eq!(
        project.benchmark_exclude,
        GlobPatterns::Known(vec!["perf/generated/**".to_owned()])
    );
    assert_eq!(
        project.benchmark_include_source,
        GlobPatterns::Known(vec!["src/perf/**/*.ts".to_owned()])
    );
}

/// Verify unsupported benchmark include extglob diagnostic names benchmark field.
#[test]
fn unsupported_benchmark_include_extglob_diagnostic_names_benchmark_field() {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        r#"export default defineConfig({
            test: { benchmark: { include: ['packages/+(a|b)/**/*.bench.ts'] } },
        });"#,
    );
    let set = resolve_projects(directory.path());
    assert_eq!(set.projects.len(), 1);
    match &set.projects[0].benchmark_include {
        GlobPatterns::Unknown { reason } => {
            assert!(
                reason.contains("`benchmark.include`"),
                "diagnostic should name the benchmark include field: {reason}"
            );
            assert!(
                reason.contains("+(a|b)"),
                "diagnostic should name the offending pattern: {reason}"
            );
        }
        other => panic!("expected Unknown, got {other:?}"),
    }
}
