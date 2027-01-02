use super::*;
use std::fs;

/// Asserts the resolution landed in the unresolved state with `needle` among its
/// diagnostics -- the ending every "this array cannot be enumerated soundly" test has.
fn assert_unresolved_with_diagnostic(set: &ProjectSet, needle: &str) {
    assert!(
        set.projects.is_empty(),
        "expected no resolved projects: {set:?}"
    );
    assert!(
        set.has_unresolved_entries,
        "expected the set to say so: {set:?}"
    );
    assert!(
        set.diagnostics.iter().any(|note| note.contains(needle)),
        "expected a diagnostic containing {needle:?}: {:?}",
        set.diagnostics
    );
}

/// The reason a single resolved project's `include` is `Unknown`, asserting the singleton
/// and the `Unknown`-ness so the caller asserts only its own reason text.
fn unknown_include_reason(set: &ProjectSet) -> &str {
    assert_eq!(set.projects.len(), 1, "{set:?}");
    match &set.projects[0].include {
        GlobPatterns::Unknown { reason } => reason,
        other => panic!("expected Unknown include, got {other:?}"),
    }
}

/// `match_file` with the result asserted by value -- the form every project-scoping test
/// ends in. `why` stays at the call site; it is the test's claim.
fn assert_file_match(project: &Project, file: &Path, expected: FileMatch, why: &str) {
    assert_eq!(match_file(project, file), expected, "{why}");
}

/// The one project a test expects to have resolved, asserting the singleton.
fn single_project(set: &ProjectSet) -> &Project {
    assert_eq!(set.projects.len(), 1, "{set:?}");
    &set.projects[0]
}

/// Asserts that both globals views of `file` -- the per-file lookup and the governed
/// lookup that fails closed on ambiguity -- read as `Unknown`: the ending every ambiguous
/// multi-project case has.
fn assert_both_globals_views_unknown(set: &ProjectSet, file: &Path) {
    assert!(matches!(
        set.globals_for(file),
        GlobalsDetection::Unknown { .. }
    ));
    assert!(matches!(
        set.governed_globals_for(file),
        GovernedGlobals::Unknown { .. }
    ));
}

/// Writes `count` package configs under `packages/` plus the root `test.projects` glob that
/// references them -- the monorepo shape the project-cap tests size up and down.
fn write_glob_monorepo(root: &Path, count: usize) {
    for index in 0..count {
        write(
            root,
            &format!("packages/p{index}/vitest.config.ts"),
            "export default defineConfig({ test: { globals: true } });",
        );
    }
    write(
        root,
        "vitest.config.ts",
        "export default defineConfig({ test: { projects: ['packages/*'] } });",
    );
}

/// The minimal discovery config over `root`: empty explicit globs, no rules, no threshold --
/// what the tests that drive `discover` against a resolved project set need.
fn discovery_config(root: &Path) -> crate::config::Config {
    crate::config::Config {
        root: root.to_path_buf(),
        include: Vec::new(),
        include_is_explicit: false,
        exclude: Vec::new(),
        rules: Default::default(),
        threshold: 0,
        vitest_major: None,
        source: "test".to_owned(),
    }
}

/// The root-config refusal contract every "cannot read" shape shares: no projects, the
/// config was found, unresolved, a diagnostic containing `needle`, and `name` in every
/// failure message so a table row that regresses names itself.
fn assert_root_config_refused(set: &ProjectSet, name: &str, needle: &str) {
    assert!(set.projects.is_empty(), "{name}: {:?}", set.projects);
    assert!(set.config_found, "{name}");
    assert!(set.has_unresolved_entries, "{name}");
    assert!(
        set.diagnostics.iter().any(|note| note.contains(needle)),
        "{name}: {:?}",
        set.diagnostics
    );
}

/// The inherited-defaults tail: a project entry that reached Vitest's own defaults reads
/// `globals` disabled with the default include/exclude globs and a confidently-empty
/// `includeSource`.
fn assert_inherited_defaults(project: &Project) {
    assert!(matches!(project.globals, GlobalsDetection::Disabled { .. }));
    assert_eq!(project.include, owned(DEFAULT_INCLUDE_GLOBS));
    assert_eq!(project.exclude, owned(DEFAULT_EXCLUDE_GLOBS));
    assert_eq!(project.include_source, GlobPatterns::Known(Vec::new()));
}

/// Resolves and returns the one project, asserting its `test.name` and that its `globals`
/// reads Enabled -- the "extends resolved and inherited" ending two tests share.
fn assert_single_named_enabled<'a>(set: &'a ProjectSet, name: &str) -> &'a Project {
    let project = single_project(set);
    assert_eq!(project.name.as_deref(), Some(name));
    assert!(matches!(project.globals, GlobalsDetection::Enabled { .. }));
    project
}

/// Write fixture contents beneath the root, creating parent directories and panicking on
/// filesystem errors.
fn write(root: &Path, name: &str, contents: &str) {
    if let Some(parent) = root.join(name).parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(root.join(name), contents).unwrap();
}

/// Create and return a temporary config fixture with the requested file and source.
fn review_fixture(path: &str, source: &str) -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    write(directory.path(), path, source);
    directory
}

/// Return references to all eight modeled glob-array channels in a stable order for merge
/// assertions.
fn merge_array_channels(fields: &EffectiveTestFields) -> [&GlobPatterns; 8] {
    [
        &fields.include,
        &fields.exclude,
        &fields.include_source,
        &fields.benchmark_include,
        &fields.benchmark_exclude,
        &fields.benchmark_include_source,
        &fields.typecheck_include,
        &fields.typecheck_exclude,
    ]
}

/// Build a test-object literal assigning the pattern to every modeled glob-array channel,
/// with globals and typecheck.enabled both true.
fn merge_all_arrays(pattern: &str) -> String {
    format!("{{ globals: true, include: ['{pattern}'], exclude: ['{pattern}'], includeSource: ['{pattern}'], benchmark: {{ include: ['{pattern}'], exclude: ['{pattern}'], includeSource: ['{pattern}'] }}, typecheck: {{ enabled: true, include: ['{pattern}'], exclude: ['{pattern}'] }} }}")
}

/// Write base/override config fixtures and return their resolved project name and effective
/// fields.
fn merged_review_fields(
    root: &Path,
    base: &str,
    own: &str,
) -> (Option<String>, EffectiveTestFields) {
    write(
        root,
        "base.ts",
        &format!("export default {{ test: {base} }};"),
    );
    write(root, "merged.ts", &format!("import {{ mergeConfig }} from 'vitest/config'; import base from './base'; export default mergeConfig(base, {{ test: {own} }});"));
    resolve_standalone_config(&root.join("merged.ts")).unwrap()
}

/// Resolves the `test.projects` of the literal root config `source` at `root` with
/// `entries_visited` of the walk budget already spent.
fn resolve_with_spent_budget(root: &Path, source: &str, entries_visited: usize) -> ProjectSet {
    let masked = mask_non_code(source).unwrap();
    let original: Vec<char> = source.chars().collect();
    let ConfigObject::Found(open, close) = locate_config_object(&masked) else {
        panic!("literal config")
    };
    let TestObject::Found(test_open, test_close) = locate_test_object(&masked, open + 1..close)
    else {
        panic!("literal test")
    };
    let mut budget = Budget {
        entries_visited,
        ..Budget::default()
    };
    resolve_projects_array(
        root,
        &root.join("vitest.config.ts"),
        &masked,
        &original,
        test_open + 1..test_close,
        None,
        &mut budget,
    )
}

fn named_base_project(base_source: &str) -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    write(directory.path(), "base.ts", base_source);
    write(
        directory.path(),
        "vitest.config.ts",
        "import { defineConfig, mergeConfig } from 'vitest/config';\n\
         import { base } from './base';\n\
         export default mergeConfig(base, defineConfig({ test: { projects: ['./pkg'] } }));",
    );
    write(
        directory.path(),
        "pkg/vitest.config.ts",
        "import { defineProject, mergeConfig } from 'vitest/config';\n\
         import { base } from '../base';\n\
         export default mergeConfig(base, defineProject({ test: { name: 'pkg' } }));",
    );
    directory
}

fn default_base_project(root_config: &str, project_config: &str) -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "base.ts",
        "export default { test: { globals: true } };",
    );
    write(directory.path(), "vitest.config.ts", root_config);
    write(directory.path(), "pkg/vitest.config.ts", project_config);
    directory
}

// --- `globals_for` / `governed_globals_for` / the unanimity shortcut ------------------------

/// Two inline projects whose `exclude` is a spread this scan cannot read, so any file they
/// include resolves to `ProjectGovernance::Unknown` and the `globals` answer has to come from
/// the unanimity shortcut (or stay `Unknown`). `a_globals`/`b_globals` are spliced in verbatim
/// so a caller can make the two agree, disagree, or be unreadable.
fn ambiguous_projects_config(a_globals: &str, b_globals: &str) -> String {
    format!(
        "export default defineConfig({{ test: {{ projects: [\n  \
         {{ test: {{ name: 'a', globals: {a_globals}, include: ['a/**/*.test.ts'], \
         exclude: configDefaults.exclude }} }},\n  \
         {{ test: {{ name: 'b', globals: {b_globals}, include: ['b/**/*.test.ts'], \
         exclude: configDefaults.exclude }} }},\n] }} }});"
    )
}

/// The `GlobPatterns::Known` a `&[&str]` default constant should resolve to.
fn owned(patterns: &[&str]) -> GlobPatterns {
    GlobPatterns::Known(patterns.iter().map(|p| (*p).to_owned()).collect())
}

// ---------------------------------------------------------------------------------------------
// Confinement of configuration-derived paths to the analysis root.
// ---------------------------------------------------------------------------------------------

/// An analysis root with a sibling directory outside it, under one temporary directory.
struct Escape {
    _guard: tempfile::TempDir,
    /// The canonical root, as `Config::load` hands it to `resolve_projects`.
    root: PathBuf,
    /// The canonical sibling outside the root.
    outside: PathBuf,
    /// The root and sibling spelled as the temporary directory reports them (no verbatim prefix
    /// on Windows), for absolute paths written into a config.
    root_spelled: PathBuf,
    outside_spelled: PathBuf,
}

/// Builds the [`Escape`] layout; `outside` holds a project config reading `globals: true`, the
/// observable a leaked read would add to the result.
fn escape_fixture() -> Escape {
    let guard = tempfile::tempdir().unwrap();
    let root_spelled = guard.path().join("root");
    let outside_spelled = guard.path().join("outside");
    fs::create_dir_all(&root_spelled).unwrap();
    write(
        &outside_spelled,
        "vitest.config.ts",
        "export default { test: { globals: true, name: 'outside' } };",
    );
    Escape {
        root: root_spelled.canonicalize().unwrap(),
        outside: outside_spelled.canonicalize().unwrap(),
        root_spelled,
        outside_spelled,
        _guard: guard,
    }
}

/// `path` as a forward-slash string safe to embed in a JavaScript string literal.
fn js_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// Asserts the entry was refused for leaving the root: nothing resolved, the set says it is
/// incomplete, and the diagnostic names the reason.
fn assert_refused_outside(set: &ProjectSet, why: &str) {
    assert!(set.projects.is_empty(), "{why}: {:?}", set.projects);
    assert!(set.has_unresolved_entries, "{why}: {set:?}");
    assert!(
        set.diagnostics
            .iter()
            .any(|note| note.contains("outside the analysis root")),
        "{why}: {:?}",
        set.diagnostics
    );
}

/// The reason a project's `globals` is `Unknown`, asserting that it is.
fn unknown_globals_reason(project: &Project) -> &str {
    match &project.globals {
        GlobalsDetection::Unknown { reason } => reason,
        other => panic!("expected Unknown globals, got {other:?}"),
    }
}

/// The alternatives a brace pattern stands for, or `None` when it is not enumerated.
fn listed(pattern: &str) -> Option<Vec<String>> {
    match brace_alternatives(pattern) {
        BraceAlternatives::Listed(all) => Some(all),
        BraceAlternatives::None | BraceAlternatives::TooMany => None,
    }
}

mod forwarded_config;
mod glob_budget;
mod glob_ignore;

mod benchmark_lookup;
mod comparison_scope;
mod config_exports;
mod config_exports_2;
mod configuration_defaults;
mod configuration_defaults_2;
mod glob_shapes;
mod glob_shapes_2;
mod literals;
mod literals_2;
mod merge_arrays;
mod merge_provenance;
mod merge_provenance_2;
mod merge_refusals;
mod path_confinement;
mod path_confinement_2;
mod project_calls;
mod project_governance;
mod project_governance_2;
mod project_lists;
mod project_lists_2;
mod scope_channels;
mod scope_channels_2;
