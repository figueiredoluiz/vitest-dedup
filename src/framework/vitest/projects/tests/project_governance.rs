//! Existing project governance contracts, sharing the original fixtures.
use super::*;

// --- Root configuration files this scan has to refuse ---------------------------------------

/// Verify a root config this scan cannot read resolves no projects but stays config found.
#[test]
fn a_root_config_this_scan_cannot_read_resolves_no_projects_but_stays_config_found() {
    // Every refusal shape at the root shares one contract: no projects, `config_found` true
    // (a config *does* exist -- this is not the plain-library case), `has_unresolved_entries`
    // true so no file resolves to a confident `NotIncluded`, and a diagnostic naming the
    // reason. Swept across all five shapes rather than one, because fixing the arm that was
    // reported and not its four siblings is how these regress.
    for (name, source, needle) in [
        (
            "unterminated string",
            "export default defineConfig({ test: { globals: true, name: 'oops\n' } });",
            "unterminated",
        ),
        (
            "no export default",
            "const config = { test: { globals: true } };\nmodule.exports = config;\n",
            "no `export default`",
        ),
        (
            "function-valued default export",
            "export default () => ({ test: { globals: true } });",
            "not an object literal",
        ),
        (
            "unclosed object literal",
            "export default { test: { globals: true };",
            "never closes",
        ),
        (
            "non-literal test value",
            "export default defineConfig({ test: sharedTest });",
            "sets `test` to something this scan cannot read",
        ),
    ] {
        let directory = tempfile::tempdir().unwrap();
        write(directory.path(), "vitest.config.ts", source);
        let set = resolve_projects(directory.path());
        assert_root_config_refused(&set, name, needle);
        assert!(
            matches!(
                set.governing_project(&directory.path().join("src/a.test.ts")),
                ProjectGovernance::Unknown { .. }
            ),
            "{name}: an unreadable config must not leave files confidently NotIncluded"
        );
    }
}

/// Verify a root config with no test key still resolves one project on vitest defaults.
#[test]
fn a_root_config_with_no_test_key_still_resolves_one_project_on_vitest_defaults() {
    // A Vite config that never mentions `test` is a perfectly ordinary Vitest project: Vitest
    // applies its own defaults. Resolving nothing here would make every test file in such a
    // repository ungoverned.
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        "export default defineConfig({ plugins: [vue()] });",
    );
    let set = resolve_projects(directory.path());
    assert!(!set.has_unresolved_entries);
    let project = single_project(&set);
    assert_eq!(project.name, None);
    assert_inherited_defaults(project);
    assert!(matches!(
        set.governing_project(&directory.path().join("src/a.test.ts")),
        ProjectGovernance::Governed(_)
    ));
}

/// Verify a projects array that never closes resolves nothing.
#[test]
fn a_projects_array_that_never_closes_resolves_nothing() {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        "export default defineConfig({ test: { projects: [ } });",
    );
    let set = resolve_projects(directory.path());
    assert_unresolved_with_diagnostic(&set, "never reaches a matching `]`");
}

/// Verify an include array that never closes is unknown rather than empty.
#[test]
fn an_include_array_that_never_closes_is_unknown_rather_than_empty() {
    // An unclosed `[` must not read as "no patterns": an empty `include` list excludes every
    // file in the project, which looks exactly like a project that genuinely has no tests.
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        "export default defineConfig({ test: { include: [ } });",
    );
    let set = resolve_projects(directory.path());
    let reason = unknown_include_reason(&set);
    assert!(reason.contains("never reaches a matching `]`"), "{reason}");
}

/// Verify a comment between a key and its value does not hide the value.
#[test]
fn a_comment_between_a_key_and_its_value_does_not_hide_the_value() {
    // The value skip runs over the *original* source, so it has to step over comments itself.
    // If it stopped at the `/`, both arrays would read as "set to something other than an
    // array literal" and a correctly-configured project would resolve to `Unknown`.
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        "export default defineConfig({ test: {\n  include: /* keep in sync with tsconfig */ \
         ['src/**/*.test.ts'],\n  exclude: // legacy layout\n    ['dist/**'],\n} });",
    );
    let set = resolve_projects(directory.path());
    assert_eq!(
        set.projects[0].include,
        GlobPatterns::Known(vec!["src/**/*.test.ts".to_owned()])
    );
    assert_eq!(
        set.projects[0].exclude,
        GlobPatterns::Known(vec!["dist/**".to_owned()])
    );
}

/// Verify a name key with no value leaves the project unnamed without disturbing globals.
#[test]
fn a_name_key_with_no_value_leaves_the_project_unnamed_without_disturbing_globals() {
    // A truncated `name:` yields an empty value extent. Reading that as a string would either
    // panic on the empty range or invent a name; it must simply be absent, and must not stop
    // the sibling `globals` key from being read.
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        "export default defineConfig({ test: { name: , globals: true } });",
    );
    let set = resolve_projects(directory.path());
    assert_eq!(set.projects.len(), 1);
    assert_eq!(set.projects[0].name, None);
    assert!(matches!(
        set.projects[0].globals,
        GlobalsDetection::Enabled { .. }
    ));
}

// --- `test.projects` entries: inheritance, references, and refusals -------------------------

/// Verify an unresolvable extends value leaves every unset field unknown.
#[test]
fn an_unresolvable_extends_value_leaves_every_unset_field_unknown() {
    // `extends` that is neither a boolean nor a string literal is the dangerous case: the
    // entry might be inheriting the root's `globals: true`, or might be replacing it. Falling
    // back to the root (or to Vitest's defaults) would be a guess in a direction that silently
    // changes which files get analyzed, so every field the entry does not set itself is
    // `Unknown` -- note the root below says `globals: true` and the entry must NOT report that.
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        "export default defineConfig({ test: { globals: true, projects: [\n  \
         { extends: makeBase({ shared: true }), test: { name: 'x' } },\n] } });",
    );
    let set = resolve_projects(directory.path());
    let project = single_project(&set);
    assert_eq!(project.name.as_deref(), Some("x"));
    match &project.globals {
        GlobalsDetection::Unknown { reason } => assert!(
            reason.contains("something other than a boolean or a string literal"),
            "{reason}"
        ),
        other => panic!("expected Unknown globals, got {other:?}"),
    }
    for (field, patterns) in [
        ("include", &project.include),
        ("exclude", &project.exclude),
        ("includeSource", &project.include_source),
        ("benchmark.include", &project.benchmark_include),
        ("benchmark.exclude", &project.benchmark_exclude),
        ("benchmark.includeSource", &project.benchmark_include_source),
    ] {
        assert!(
            matches!(patterns, GlobPatterns::Unknown { .. }),
            "{field} should be Unknown, got {patterns:?}"
        );
    }
}

/// Verify extends by string path to another file inherits that files fields.
#[test]
fn extends_by_string_path_to_another_file_inherits_that_files_fields() {
    // A real observed shape, except pointing at a sibling config rather than at itself: the
    // entry sets only its own `name`, and everything else has to come from the file it names.
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "base.vitest.config.ts",
        "export default defineConfig({ test: { globals: true, include: ['pkg/**/*.test.ts'] } });",
    );
    write(
        directory.path(),
        "vitest.config.ts",
        "export default defineConfig({ test: { projects: [\n  \
         { extends: './base.vitest.config.ts', test: { name: 'x' } },\n] } });",
    );
    let set = resolve_projects(directory.path());
    let project = assert_single_named_enabled(&set, "x");
    assert_eq!(
        project.include,
        GlobPatterns::Known(vec!["pkg/**/*.test.ts".to_owned()])
    );
}

/// Verify extends by string path to a missing file is unresolvable not ignored.
#[test]
fn extends_by_string_path_to_a_missing_file_is_unresolvable_not_ignored() {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        "export default defineConfig({ test: { globals: true, projects: [\n  \
         { extends: './missing.vitest.config.ts', test: { name: 'x' } },\n] } });",
    );
    let set = resolve_projects(directory.path());
    assert_eq!(set.projects.len(), 1);
    match &set.projects[0].globals {
        GlobalsDetection::Unknown { reason } => assert!(
            reason.contains("could not load and parse as a base configuration"),
            "{reason}"
        ),
        other => panic!("expected Unknown globals for a missing extends target, got {other:?}"),
    }
}

/// Verify an inline entry with no test key inherits the whole root configuration.
#[test]
fn an_inline_entry_with_no_test_key_inherits_the_whole_root_configuration() {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        "export default defineConfig({ test: { globals: true, include: ['src/**/*.test.ts'], \
         projects: [{ extends: true }] } });",
    );
    let set = resolve_projects(directory.path());
    let project = single_project(&set);
    assert_eq!(project.name, None);
    assert!(matches!(project.globals, GlobalsDetection::Enabled { .. }));
    assert_eq!(
        project.include,
        GlobPatterns::Known(vec!["src/**/*.test.ts".to_owned()])
    );
}
