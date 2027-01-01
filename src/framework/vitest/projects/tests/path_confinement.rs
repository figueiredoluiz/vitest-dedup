//! Existing path confinement contracts, sharing the original fixtures.
use super::*;

/// A `test.projects` string entry that leaves the root is refused whether it is written with `..`,
/// as an absolute path, as a glob, or as an explicit config file, and the outside config is not
/// read (its `globals: true` never reaches the result).
#[test]
fn projects_entry_outside_the_root_is_refused() {
    let fixture = escape_fixture();
    let absolute = js_path(&fixture.outside_spelled);
    let patterns = [
        "../outside".to_owned(),
        "./../outside".to_owned(),
        absolute.clone(),
        "../out*".to_owned(),
        "../outside/vitest.config.ts".to_owned(),
        format!("{absolute}/vitest.config.ts"),
        "../missing".to_owned(),
    ];
    for pattern in patterns {
        write(
            &fixture.root,
            "vitest.config.ts",
            &format!("export default {{ test: {{ projects: ['{pattern}'] }} }};"),
        );
        assert_refused_outside(&resolve_projects(&fixture.root), &pattern);
    }
}

/// Retention control for the refusal: entries that stay inside the root, including a glob and a
/// literal directory, still resolve, and an escaping entry beside them leaves them intact.
#[test]
fn projects_entry_inside_the_root_still_resolves() {
    let fixture = escape_fixture();
    write(
        &fixture.root,
        "pkg/vitest.config.ts",
        "export default { test: { globals: true } };",
    );
    write(
        &fixture.root,
        "more/one/vitest.config.ts",
        "export default { test: { globals: true } };",
    );
    for pattern in ["pkg", "./pkg", "more/*", "pkg/vitest.config.ts"] {
        write(
            &fixture.root,
            "vitest.config.ts",
            &format!("export default {{ test: {{ projects: ['{pattern}'] }} }};"),
        );
        let set = resolve_projects(&fixture.root);
        assert!(
            !set.has_unresolved_entries,
            "{pattern}: {:?}",
            set.diagnostics
        );
        assert_eq!(set.projects.len(), 1, "{pattern}");
        assert!(matches!(
            set.projects[0].globals,
            GlobalsDetection::Enabled { .. }
        ));
    }
    write(
        &fixture.root,
        "vitest.config.ts",
        "export default { test: { projects: ['pkg', '../outside'] } };",
    );
    let set = resolve_projects(&fixture.root);
    assert_eq!(set.projects.len(), 1, "the inside entry survives");
    assert!(set.has_unresolved_entries, "the outside entry is flagged");
    assert!(set
        .diagnostics
        .iter()
        .any(|note| note.contains("`../outside`") && note.contains("outside the analysis root")));
}

/// A symlinked project directory or config file that leaves the root is refused; one that stays
/// inside resolves. Skipped (visibly) where symlinks cannot be created.
#[test]
#[cfg_attr(windows, ignore = "requires permission to create directory symlinks")]
fn projects_entry_through_a_symlink_is_judged_by_its_target() {
    let fixture = escape_fixture();
    write(
        &fixture.root,
        "real/vitest.config.ts",
        "export default { test: { globals: true } };",
    );
    fs::create_dir_all(fixture.root.join("holder")).unwrap();
    assert!(crate::confine::try_symlink(
        &fixture.outside,
        &fixture.root.join("escape")
    ));
    assert!(crate::confine::try_symlink(
        &fixture.outside.join("vitest.config.ts"),
        &fixture.root.join("holder/vitest.config.ts")
    ));
    assert!(crate::confine::try_symlink(
        &fixture.root.join("real"),
        &fixture.root.join("alias")
    ));
    for pattern in ["escape", "holder", "hold*"] {
        write(
            &fixture.root,
            "vitest.config.ts",
            &format!("export default {{ test: {{ projects: ['{pattern}'] }} }};"),
        );
        assert_refused_outside(&resolve_projects(&fixture.root), pattern);
    }
    write(
        &fixture.root,
        "vitest.config.ts",
        "export default { test: { projects: ['alias'] } };",
    );
    let set = resolve_projects(&fixture.root);
    assert!(!set.has_unresolved_entries, "{:?}", set.diagnostics);
    assert_eq!(set.projects.len(), 1);
}

/// A root that is itself reached through a symlink resolves an entry spelled either way.
#[test]
#[cfg_attr(windows, ignore = "requires permission to create directory symlinks")]
fn projects_entry_resolves_when_the_root_is_reached_through_a_symlink() {
    let guard = tempfile::tempdir().unwrap();
    let real = guard.path().join("real-root");
    let alias = guard.path().join("alias-root");
    write(
        &real,
        "pkg/vitest.config.ts",
        "export default { test: { globals: true } };",
    );
    assert!(crate::confine::try_symlink(&real, &alias));
    for (root, entry) in [
        (&alias, "pkg".to_owned()),
        (&real, "pkg".to_owned()),
        (&alias, js_path(&real.join("pkg"))),
        (&real, js_path(&alias.join("pkg"))),
    ] {
        write(
            root,
            "vitest.config.ts",
            &format!("export default {{ test: {{ projects: ['{entry}'] }} }};"),
        );
        let set = resolve_projects(root);
        assert!(
            !set.has_unresolved_entries,
            "{entry}: {:?}",
            set.diagnostics
        );
        assert_eq!(set.projects.len(), 1, "{entry}");
    }
}

/// The `glob.sync('<literal>')` project list is confined like a string entry.
#[test]
fn glob_sync_project_list_outside_the_root_is_refused() {
    let fixture = escape_fixture();
    write(
        &fixture.root,
        "vitest.config.ts",
        "import { glob } from 'glob'\nexport default { test: { projects: glob.sync('../outside') } };",
    );
    assert_refused_outside(&resolve_projects(&fixture.root), "glob.sync");
    write(
        &fixture.root,
        "pkg/vitest.config.ts",
        "export default { test: { globals: true } };",
    );
    write(
        &fixture.root,
        "vitest.config.ts",
        "import { glob } from 'glob'\nexport default { test: { projects: glob.sync('./*/vitest.config.ts') } };",
    );
    let set = resolve_projects(&fixture.root);
    assert!(!set.has_unresolved_entries, "{:?}", set.diagnostics);
    assert_eq!(set.projects.len(), 1);
}

/// A legacy workspace file's entries are confined like a `test.projects` array.
#[test]
fn workspace_file_entry_outside_the_root_is_refused() {
    let fixture = escape_fixture();
    write(
        &fixture.root,
        "vitest.workspace.ts",
        "export default ['../outside']",
    );
    assert_refused_outside(&resolve_projects(&fixture.root), "workspace file");
}

/// An inline project's string `extends` that leaves the root is not read; the project degrades to
/// an unresolvable base. Spellings that fold back inside, or reach a package under the root,
/// still load.
#[test]
fn extends_outside_the_root_is_refused_and_inside_is_kept() {
    let fixture = escape_fixture();
    write_extends_bases(&fixture);
    let absolute = js_path(&fixture.outside_spelled.join("base.ts"));
    for target in [
        "../outside/base.ts".to_owned(),
        "../outside/vitest.config.ts".to_owned(),
        absolute,
    ] {
        write(
            &fixture.root,
            "vitest.config.ts",
            &format!(
                "export default {{ test: {{ projects: [{{ extends: '{target}', test: {{ name: 'x' }} }}] }} }};"
            ),
        );
        let set = resolve_projects(&fixture.root);
        let project = single_project(&set);
        let reason = unknown_globals_reason(project);
        assert!(
            reason.contains("resolves outside the analysis root and was not read"),
            "{target}: {reason}"
        );
    }
    for target in [
        "./shared/base.ts",
        "./shared/../shared/base.ts",
        "./node_modules/@scope/preset/vitest.config.ts",
    ] {
        write(
            &fixture.root,
            "vitest.config.ts",
            &format!(
                "export default {{ test: {{ projects: [{{ extends: '{target}', test: {{ name: 'x' }} }}] }} }};"
            ),
        );
        let set = resolve_projects(&fixture.root);
        assert_single_named_enabled(&set, "x");
    }
}

/// A symlinked `extends` target is judged by where it lands.
#[test]
#[cfg_attr(windows, ignore = "requires permission to create directory symlinks")]
fn extends_through_a_symlink_is_judged_by_its_target() {
    let fixture = escape_fixture();
    write(
        &fixture.root,
        "shared/base.ts",
        "export default { test: { globals: true } };",
    );
    assert!(crate::confine::try_symlink(
        &fixture.outside.join("vitest.config.ts"),
        &fixture.root.join("escape.ts"),
    ));
    assert!(crate::confine::try_symlink(
        &fixture.root.join("shared/base.ts"),
        &fixture.root.join("inside.ts")
    ));
    write(
        &fixture.root,
        "vitest.config.ts",
        "export default { test: { projects: [{ extends: './escape.ts', test: { name: 'x' } }] } };",
    );
    let set = resolve_projects(&fixture.root);
    assert!(unknown_globals_reason(single_project(&set)).contains("outside the analysis root"));
    write(
        &fixture.root,
        "vitest.config.ts",
        "export default { test: { projects: [{ extends: './inside.ts', test: { name: 'x' } }] } };",
    );
    assert_single_named_enabled(&resolve_projects(&fixture.root), "x");
}

/// Give the outside, local and package bases the same admitting globals.
fn write_extends_bases(fixture: &Escape) {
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
    write(
        &fixture.root,
        "node_modules/@scope/preset/vitest.config.ts",
        "export default { test: { globals: true } };",
    );
}
