//! Existing configuration defaults 2 contracts, sharing the original fixtures.
use super::*;

/// Typecheck includes and excludes share the test and benchmark component contract.
#[test]
fn typecheck_globs_keep_single_wildcards_inside_one_component() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write(
        root,
        "vitest.config.ts",
        "export default { test: { include: [], benchmark: { include: [] }, typecheck: { enabled: true, include: ['src/*.test-d.ts'], exclude: [] } } };",
    );
    let set = resolve_projects(root);
    let project = single_project(&set);
    assert_file_match(
        project,
        &root.join("src/a.test-d.ts"),
        FileMatch::Yes,
        "direct type test retained",
    );
    assert_file_match(
        project,
        &root.join("src/deep/n.test-d.ts"),
        FileMatch::No,
        "single star does not recurse",
    );
    let mut project = project.clone();
    project.typecheck_include = owned(&["src/**/*.test-d.ts"]);
    project.typecheck_exclude = owned(&["src/*.test-d.ts"]);
    assert_file_match(
        &project,
        &root.join("src/a.test-d.ts"),
        FileMatch::No,
        "direct exclusion retained",
    );
    assert_file_match(
        &project,
        &root.join("src/deep/n.test-d.ts"),
        FileMatch::Yes,
        "direct exclusion does not erase nested positive",
    );
}
