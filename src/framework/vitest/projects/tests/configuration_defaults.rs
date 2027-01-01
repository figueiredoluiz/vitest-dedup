//! Existing configuration defaults contracts, sharing the original fixtures.
use super::*;

/// Pins the current conservative handling of `.//` and `../` project-glob prefixes while
/// accepting a leading `./`. Mid-path `./` segments are deliberately outside this test.
/// This is a reader-boundary control, not a claim of runtime glob parity for refused forms.
#[test]
fn a_dot_slash_in_a_non_initial_segment_is_not_stripped() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "configs/vitest.config.ts",
        "export default {};\n",
    );
    let root = dir.path();
    let mut budget = Budget::default();

    // The literal directory entry and the glob entry, bare: both must find the project
    // config, or the forms below prove nothing about normalization.
    let literal = expand_project_path(root, "configs", &mut budget).paths;
    assert_eq!(
        literal.len(),
        1,
        "the bare literal entry finds the project config"
    );
    let globbed = expand_project_path(root, "configs/*.ts", &mut budget).paths;
    assert_eq!(
        globbed.len(),
        1,
        "the bare glob entry finds the project config"
    );

    // A LEADING ./ is the one form that must normalize away (the S1 site this guards).
    for pattern in ["./configs", "./configs/*.ts"] {
        let expanded = expand_project_path(root, pattern, &mut budget).paths;
        assert_eq!(expanded.len(), 1, "`{pattern}` must match its bare form");
    }

    // A `.//` or `../` prefix must stay its own pattern: folding either to the bare form
    // would let an over-broad normalization silently widen what a projects entry claims --
    // `../` past the root especially. (`pkg/./x` is deliberately NOT in this list: a
    // mid-path `./` is filesystem-transparent here, which is path resolution, not a
    // normalization this guard has an opinion about.)
    for pattern in [".//configs/*.ts", "../configs/*.ts"] {
        let expanded = expand_project_path(root, pattern, &mut budget).paths;
        assert!(
            expanded.is_empty(),
            "`{pattern}` folds to the bare pattern and stops being its own pattern: {expanded:?}"
        );
    }
}

/// R17 (S2's flag half): a project config this scan cannot read must set
/// `project_config_degraded` in discovery's result, not only print a message to stderr. Ten
/// of the twenty-three `test.projects` repositories in the 2026-09-27 scan had the flag false
/// while stderr carried the degraded-config message; this pins the half that works and the
/// shape the fix must generalize.
#[test]
fn a_degraded_project_config_sets_project_config_degraded() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "pkg/api.spec.ts",
        "import { it } from 'vitest'; it('works', () => {});\n",
    );
    write(dir.path(), "pkg/vitest.config.ts", "export default 1;\n");
    write(
        dir.path(),
        "vitest.config.ts",
        "export default defineConfig({ test: { projects: ['pkg'] } });",
    );
    let set = resolve_projects(dir.path());
    let config = discovery_config(dir.path());
    let discovered = crate::discovery::discover(&config, Some(&set)).unwrap();
    assert!(
        discovered.project_config_degraded,
        "an unreadable project config must degrade the result, not only log"
    );
}

/// A project entry's `test.root` scopes inherited default includes to that directory,
/// retaining its tests without claiming files outside it.
#[test]
fn projects_entry_root_is_prefixed_to_inherited_default_includes() {
    let dir = tempfile::tempdir().unwrap();
    // Canonicalized because that is the form `main.rs` resolves projects from (the config's
    // own root), and the form a declared `root:` is canonicalized to before comparison.
    let root = dir.path().canonicalize().unwrap();
    write(
        &root,
        "pkg/api.spec.ts",
        "import { it } from 'vitest'; it('works', () => {});\n",
    );
    write(
        &root,
        "legacy/old.spec.ts",
        "import { it } from 'vitest'; it('old', () => {});\n",
    );
    write(
        &root,
        "vitest.config.ts",
        "export default defineConfig({ test: { projects: [{ test: { name: 'pkg', root: './pkg' } }] } });",
    );
    let set = resolve_projects(&root);
    let project = &set.projects[0];
    assert_file_match(
        project,
        &root.join("pkg/api.spec.ts"),
        FileMatch::Yes,
        "files under root: belong to the project",
    );
    assert_file_match(
        project,
        &root.join("legacy/old.spec.ts"),
        FileMatch::No,
        "files outside root: must not be claimed by inherited default includes",
    );
}

/// A declared `root:`/`dir:` whose text carries `..` components but still resolves inside
/// the analysis root must match that directory's files. `Path` comparisons are lexical, so
/// storing `root/pkg/../pkg` unresolved means `strip_prefix` never matches the canonical
/// paths discovery reports -- the project would silently claim nothing while the run stayed
/// complete. Found by review on the duplication pass; the fix canonicalizes the joined
/// directory before storing it.
#[test]
fn projects_entry_root_with_parent_components_still_matches_its_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    write(
        &root,
        "pkg/api.spec.ts",
        "import { it } from 'vitest'; it('works', () => {});\n",
    );
    write(
        &root,
        "legacy/old.spec.ts",
        "import { it } from 'vitest'; it('old', () => {});\n",
    );
    write(
        &root,
        "vitest.config.ts",
        "export default defineConfig({ test: { projects: [{ test: { name: 'pkg', root: './pkg/../pkg' } }] } });",
    );
    let set = resolve_projects(&root);
    let project = &set.projects[0];
    assert_file_match(
        project,
        &root.join("pkg/api.spec.ts"),
        FileMatch::Yes,
        "a parent-component root that resolves inside the analysis root still names its \
         directory",
    );
    assert_file_match(
        project,
        &root.join("legacy/old.spec.ts"),
        FileMatch::No,
        "resolving the root must not widen it: files outside the resolved directory stay out",
    );
}

/// A project entry's `test.dir` scopes include patterns to that directory, so
/// `src/**/*.spec.ts` reaches `pkg/src/`.
#[test]
fn projects_entry_dir_scopes_relative_includes() {
    let dir = tempfile::tempdir().unwrap();
    // Canonicalized to match the form `main.rs` resolves projects from; see the `root:`
    // test above.
    let root = dir.path().canonicalize().unwrap();
    write(
        &root,
        "pkg/src/api.spec.ts",
        "import { it } from 'vitest'; it('works', () => {});\n",
    );
    write(
        &root,
        "vitest.config.ts",
        "export default defineConfig({ test: { projects: [{ test: { name: 'pkg', dir: './pkg', include: ['src/**/*.spec.ts'] } }] } });",
    );
    let set = resolve_projects(&root);
    let project = &set.projects[0];
    assert_file_match(
        project,
        &root.join("pkg/src/api.spec.ts"),
        FileMatch::Yes,
        "a dir:-relative include must reach files under dir:",
    );
}

/// The **precondition** S2's second half rests on, pinned separately so it cannot rot.
///
/// The fix itself lives at the CLI boundary and is asserted end to end by
/// `main.rs`'s `an_unresolved_projects_entry_degrades_the_json_run_even_when_every_file_attributes`:
/// `projectConfigDegraded` now carries `has_unresolved_entries`/`truncated`, the exact
/// condition the stderr banner names. Nothing in *this* test fails when that fix is
/// reverted, and it does not pretend otherwise -- what it pins is the half of the setup that
/// makes the other test meaningful: with an unreadable entry present but every discovered
/// file attributing to a readable project, discovery's own fell-through-to-the-defaults flag
/// stays `false`. Should discovery ever start raising it here, the CLI test would pass for
/// the wrong reason and this one goes red first, naming why.
///
/// The shape is real: 13 repositories in the 2026-09-27 scan printed the "project map is
/// incomplete" warning with `projectConfigDegraded: false`, so a JSON/CI consumer that never
/// reads stderr saw a clean run.
#[test]
fn an_unreadable_projects_entry_alone_does_not_raise_discoverys_degraded_flag() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "pkg/api.spec.ts",
        "import { it } from 'vitest'; it('works', () => {});\n",
    );
    write(
        dir.path(),
        "vitest.config.ts",
        "import { makeProjects } from './projects';\nexport default defineConfig({ test: { projects: [makeProjects('other'), { test: { name: 'pkg', include: ['pkg/**/*.spec.ts'] } }] } });",
    );
    let set = resolve_projects(dir.path());
    assert!(
        set.has_unresolved_entries,
        "precondition: the call-built entry leaves the map incomplete"
    );
    // The one discovered file attributes to the readable `pkg` project, so discovery's own
    // IncludeDegraded path never fires -- this is exactly the shape that used to pass clean.
    let config = discovery_config(dir.path());
    let discovered = crate::discovery::discover(&config, Some(&set)).unwrap();
    assert!(
        !discovered.project_config_degraded,
        "no file fell through to the defaults, so the discovery-side flag alone stays \
         silent -- which is exactly why the CLI must contribute the project-map condition"
    );
}

/// R20 (S3 sub-mechanism 3): a `test.projects` entry built by a call expression whose
/// argument this scan cannot read must mark the project set degraded, because the files that
/// entry governs cannot be attributed -- silently guessing is how a project's `globals` or
/// `include` gets missed. Measured working today via the CLI flag; pinned here at the unit
/// boundary.
#[test]
fn a_projects_entry_built_by_a_call_expression_marks_the_set_degraded() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "pkg/api.spec.ts",
        "import { it } from 'vitest'; it('works', () => {});\n",
    );
    write(
        dir.path(),
        "vitest.config.ts",
        "import { makeProjects } from './projects';\nexport default defineConfig({ test: { projects: [makeProjects('pkg')] } });",
    );
    let set = resolve_projects(dir.path());
    assert!(
        set.has_unresolved_entries,
        "an entry built by an unreadable call expression must degrade the project set"
    );
}

/// Recursive project patterns keep their single-star segment within one directory.
#[test]
fn project_path_stars_do_not_consume_directory_separators() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    for path in [
        "packages/pkg-a/vitest.config.ts",
        "packages/pkg-a/deep/vitest.config.ts",
    ] {
        write(root, path, "export default { test: { globals: true } };");
    }
    let direct = expand_project_path(
        root,
        "packages/**/pkg-*/vitest.config.ts",
        &mut Budget::default(),
    )
    .paths;
    assert_eq!(direct, vec![root.join("packages/pkg-a/vitest.config.ts")]);
    let recursive =
        expand_project_path(root, "packages/**/vitest.config.ts", &mut Budget::default()).paths;
    assert_eq!(recursive.len(), 2);
}
