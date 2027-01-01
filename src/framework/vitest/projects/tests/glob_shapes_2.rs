//! Existing glob shapes 2 contracts, sharing the original fixtures.
use super::*;

/// Verify an unreadable exclude still answers when every project agrees on globals.
#[test]
fn an_unreadable_exclude_still_answers_when_every_project_agrees_on_globals() {
    // The real shape of a public Vue framework, reduced: governance is genuinely ambiguous (one
    // project's `exclude` spreads `configDefaults.exclude`), but the ambiguity is not load-bearing
    // because every project that could plausibly govern the file says `globals: true`.
    // Without the shortcut this repository analyzes 121 tests instead of 3,479.
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        &ambiguous_projects_config("true", "true"),
    );
    let set = resolve_projects(directory.path());
    let file = directory.path().join("a/x.test.ts");
    assert!(
        matches!(
            set.governing_project(&file),
            ProjectGovernance::Unknown { .. }
        ),
        "the fixture must actually be ambiguous, or this asserts nothing"
    );
    assert!(matches!(
        set.globals_for(&file),
        GlobalsDetection::Enabled { .. }
    ));
    assert_eq!(set.governed_globals_for(&file), GovernedGlobals::Enabled);
}

/// Verify the unanimity shortcut also carries a unanimous false.
#[test]
fn the_unanimity_shortcut_also_carries_a_unanimous_false() {
    // The shortcut is about agreement, not about `true`: two projects that both disable
    // globals answer `Disabled`, not `Unknown`.
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        &ambiguous_projects_config("false", "false"),
    );
    let set = resolve_projects(directory.path());
    let file = directory.path().join("a/x.test.ts");
    assert!(matches!(
        set.globals_for(&file),
        GlobalsDetection::Disabled { .. }
    ));
    assert_eq!(set.governed_globals_for(&file), GovernedGlobals::Disabled);
}

/// Verify projects that disagree about globals leave an ambiguous file unknown.
#[test]
fn projects_that_disagree_about_globals_leave_an_ambiguous_file_unknown() {
    // This is the half of the shortcut that must NOT fire. When the candidates disagree,
    // which project governs the file decides the answer, so the ambiguity is load-bearing and
    // the fail-closed rule applies again.
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        &ambiguous_projects_config("true", "false"),
    );
    let set = resolve_projects(directory.path());
    assert_both_globals_views_unknown(&set, &directory.path().join("a/x.test.ts"));
}

/// Verify one project with an unreadable globals blocks the unanimity shortcut.
#[test]
fn one_project_with_an_unreadable_globals_blocks_the_unanimity_shortcut() {
    // The sibling of the disagreement case: everyone that *can* be read says `true`, but one
    // project's own `globals` is a non-literal expression. "All the ones I could read agree"
    // is not unanimity, and treating it as such would invent ambient tests for whichever
    // project the unreadable one turns out to be.
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        &ambiguous_projects_config("true", "process.env.CI"),
    );
    let set = resolve_projects(directory.path());
    assert_both_globals_views_unknown(&set, &directory.path().join("a/x.test.ts"));
}

// --- Matching a file against a project's glob channels --------------------------------------

/// Verify both unreadable discovery channels are reported in one reason.
#[test]
fn both_unreadable_discovery_channels_are_reported_in_one_reason() {
    // `include` and `benchmark.include` are independent channels and a file can be uncertain
    // in both at once. The combined diagnostic has to name both, or whoever reads the warning
    // fixes one unreadable value and is surprised the file is still ungoverned.
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        "export default defineConfig({ test: { include: someGlobs, benchmark: { include: someGlobs } } });",
    );
    let set = resolve_projects(directory.path());
    match set.governing_project(&directory.path().join("src/a.test.ts")) {
        ProjectGovernance::Unknown { reason } => {
            assert!(reason.contains("`include` is set to"), "{reason}");
            assert!(reason.contains("`benchmark.include` is set to"), "{reason}");
        }
        other => panic!("expected Unknown from two unreadable channels, got {other:?}"),
    }
}

/// Verify an include pattern that cannot compile leaves the file unknown not excluded.
#[test]
fn an_include_pattern_that_cannot_compile_leaves_the_file_unknown_not_excluded() {
    // A glob `globset` refuses outright must not read as "this project does not claim the
    // file": that would silently narrow discovery on a typo. It has to surface as uncertainty.
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        "export default defineConfig({ test: { include: ['src/[.test.ts'] } });",
    );
    let set = resolve_projects(directory.path());
    match set.governing_project(&directory.path().join("src/a.test.ts")) {
        ProjectGovernance::Unknown { reason } => {
            assert!(
                reason.contains("`include` patterns failed to compile"),
                "{reason}"
            );
        }
        other => panic!("expected Unknown for an uncompilable include, got {other:?}"),
    }
}

/// Verify an exclude pattern that cannot compile leaves the file unknown not included.
#[test]
fn an_exclude_pattern_that_cannot_compile_leaves_the_file_unknown_not_included() {
    // The sibling site of the `include` case above: a fix applied to one channel and not the
    // other is this module's most repeated shape of defect. Here the file *is* included, so
    // an uncompilable `exclude` must not silently resolve to "not excluded" either.
    let directory = tempfile::tempdir().unwrap();
    write(
        directory.path(),
        "vitest.config.ts",
        "export default defineConfig({ test: { include: ['src/**/*.test.ts'], exclude: ['dist/['] } });",
    );
    let set = resolve_projects(directory.path());
    match set.governing_project(&directory.path().join("src/a.test.ts")) {
        ProjectGovernance::Unknown { reason } => {
            assert!(
                reason.contains("`exclude` patterns failed to compile"),
                "{reason}"
            );
        }
        other => panic!("expected Unknown for an uncompilable exclude, got {other:?}"),
    }
}
