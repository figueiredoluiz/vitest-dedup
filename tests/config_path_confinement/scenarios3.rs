//! Owned configuration confinement scenarios.
use super::*;

/// A glob that also matches a symlink out of the tree reports it, even when another match resolves.
#[test]
#[cfg_attr(windows, ignore = "requires Windows symlink privileges")]
fn a_glob_match_that_is_a_symlink_out_of_the_tree_is_reported() {
    let layout = layout();
    move_tests_into_pkg(&layout);
    write(&layout.outside, "vitest.config.ts", PROJECT);
    write(&layout.root, "pkg/vitest.config.ts", PROJECT);
    symlink(&layout.outside, &layout.root.join("pkz"));
    write(
        &layout.root,
        "vitest.config.ts",
        "export default { test: { projects: ['pk*'] } };\n",
    );
    assert_refused(&run(&layout.root), "glob matching a symlink out");
}

/// A symlinked directory in the middle of a project glob is never entered, but Vitest follows it:
/// one that leaves the tree is reported, one that stays inside is not.
#[test]
#[cfg_attr(windows, ignore = "requires Windows symlink privileges")]
fn a_symlinked_directory_inside_a_project_glob_is_judged_by_its_target() {
    let layout = layout();
    fs::remove_file(layout.root.join("arith.test.ts")).unwrap();
    write(&layout.root, "packages/local/arith.test.ts", TESTS);
    write(&layout.root, "packages/local/vitest.config.ts", PROJECT);
    write(&layout.outside, "vitest.config.ts", PROJECT);
    write(
        &layout.root,
        "vitest.config.ts",
        "export default { test: { projects: ['packages/*/vitest.config.ts'] } };\n",
    );
    symlink(
        &layout.root.join("packages/local"),
        &layout.root.join("packages/alias"),
    );
    assert_kept(&run(&layout.root), "a link that stays inside");
    symlink(&layout.outside, &layout.root.join("packages/escape"));
    assert_refused(&run(&layout.root), "a link that leaves the tree");
}

/// An alternative inside a brace group is judged on its own: one that leaves the tree is reported
/// although the others match, and one that folds back inside is kept.
#[test]
fn a_brace_alternative_that_leaves_the_tree_is_reported() {
    let layout = layout();
    move_tests_into_pkg(&layout);
    write(&layout.root, "pkg/vitest.config.ts", PROJECT);
    write(&layout.outside, "vitest.config.ts", PROJECT);
    // More alternatives than are enumerated, so the entry cannot be judged one by one.
    let many = |last: &str| format!("{{{}{last}}}", "pkg,".repeat(70));
    let (many_out, many_in) = (many("../outside"), many("pkg"));
    for (entry, refused) in [
        ("{pkg,../outside}", true),
        ("{pkg,pkg/../pkg}", false),
        (many_out.as_str(), true),
        (many_in.as_str(), false),
    ] {
        write(
            &layout.root,
            "vitest.config.ts",
            &format!("export default {{ test: {{ projects: ['{entry}'] }} }};\n"),
        );
        let outcome = run(&layout.root);
        if refused {
            assert_refused(&outcome, entry);
        } else {
            assert_kept(&outcome, entry);
        }
    }
}

/// A refused `extends` is reported whatever the project sets itself: the settings that would have
/// come from the refused file being explicit must not make the refusal vanish.
#[test]
fn an_outside_extends_is_reported_even_when_the_project_sets_everything_itself() {
    let layout = layout();
    write(
        &layout.outside,
        "base.ts",
        "export default { test: { globals: true } };\n",
    );
    write(
        &layout.root,
        "shared/base.ts",
        "export default { test: { globals: true } };\n",
    );
    for (target, refused) in [("../outside/base.ts", true), ("./shared/base.ts", false)] {
        write(
            &layout.root,
            "vitest.config.ts",
            &format!(
                "export default {{ test: {{ projects: [{{ extends: '{target}', test: {{ {EXPLICIT_SETTINGS} }} }}] }} }};\n"
            ),
        );
        let outcome = run(&layout.root);
        if refused {
            assert_refused(&outcome, target);
        } else {
            assert_kept(&outcome, target);
        }
    }
}
