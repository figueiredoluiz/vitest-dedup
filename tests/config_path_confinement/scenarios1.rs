//! Owned configuration confinement scenarios.
use super::*;

/// A `test.projects` entry is confined, whether written with `..`, absolutely, or as a glob.
#[test]
fn projects_entries_outside_the_root_are_refused() {
    let layout = layout();
    move_tests_into_pkg(&layout);
    write(&layout.outside, "vitest.config.ts", PROJECT);
    write(&layout.root, "pkg/vitest.config.ts", PROJECT);
    let absolute = js(&layout.outside);
    for entry in [
        "../outside",
        absolute.as_str(),
        "../out*",
        "../outside/vitest.config.ts",
    ] {
        write(
            &layout.root,
            "vitest.config.ts",
            &format!("export default {{ test: {{ projects: ['{entry}'] }} }};\n"),
        );
        assert_refused(&run(&layout.root), entry);
    }
    for entry in ["pkg", "./pkg", "pk*"] {
        write(
            &layout.root,
            "vitest.config.ts",
            &format!("export default {{ test: {{ projects: ['{entry}'] }} }};\n"),
        );
        assert_kept(&run(&layout.root), entry);
    }
}

/// A symlinked project directory is judged by where it points.
#[test]
#[cfg_attr(windows, ignore = "requires Windows symlink privileges")]
fn projects_entries_through_symlinks_are_judged_by_their_target() {
    let layout = layout();
    move_tests_into_pkg(&layout);
    write(&layout.outside, "vitest.config.ts", PROJECT);
    write(&layout.root, "pkg/vitest.config.ts", PROJECT);
    symlink(&layout.outside, &layout.root.join("escape"));
    symlink(&layout.root.join("pkg"), &layout.root.join("alias"));
    write(
        &layout.root,
        "vitest.config.ts",
        "export default { test: { projects: ['escape'] } };\n",
    );
    assert_refused(&run(&layout.root), "symlink out");
    write(
        &layout.root,
        "vitest.config.ts",
        "export default { test: { projects: ['alias'] } };\n",
    );
    // Files are discovered under their real path `pkg/`, which a project spelled `alias/` does not
    // claim, so the run may be incomplete; what must not happen is a refusal.
    let outcome = run(&layout.root);
    assert!(!outcome.stderr.contains(REFUSAL), "{}", outcome.stderr);
}

/// A root reached through a symlink resolves its inside entries.
#[test]
#[cfg_attr(windows, ignore = "requires Windows symlink privileges")]
fn a_root_reached_through_a_symlink_keeps_its_inside_paths() {
    let layout = layout();
    move_tests_into_pkg(&layout);
    write(&layout.root, "pkg/vitest.config.ts", PROJECT);
    let alias = layout.root.parent().unwrap().join("alias-root");
    symlink(&layout.root, &alias);
    // A canonical Windows path carries a `\\?\` prefix, whose `?` reads as a glob metacharacter,
    // so the absolute spelling is only tried elsewhere.
    let absolute = (!cfg!(windows)).then(|| js(&layout.root.canonicalize().unwrap().join("pkg")));
    let entries: Vec<String> = ["pkg".to_owned()].into_iter().chain(absolute).collect();
    for entry in &entries {
        write(
            &layout.root,
            "vitest.config.ts",
            &format!("export default {{ test: {{ projects: ['{entry}'] }} }};\n"),
        );
        assert_kept(&run(&alias), entry);
    }
}

/// An inline project's string `extends` is confined; one folding back inside is kept.
#[test]
fn extends_outside_the_root_is_refused() {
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
    let absolute = js(&layout.outside.join("base.ts"));
    for target in ["../outside/base.ts", absolute.as_str()] {
        write(
            &layout.root,
            "vitest.config.ts",
            &format!(
                "export default {{ test: {{ projects: [{{ extends: '{target}', test: {{ name: 'x' }} }}] }} }};\n"
            ),
        );
        assert_refused(&run(&layout.root), target);
    }
    for target in ["./shared/base.ts", "./shared/../shared/base.ts"] {
        write(
            &layout.root,
            "vitest.config.ts",
            &format!(
                "export default {{ test: {{ projects: [{{ extends: '{target}', test: {{ name: 'x' }} }}] }} }};\n"
            ),
        );
        assert_kept(&run(&layout.root), target);
    }
}

/// Compare the actual refusal diagnostic without predicting project admission from syntax.
fn assert_refusal_matches(root: &Path, refused: bool, context: &str) -> Outcome {
    let outcome = run(root);
    assert_eq!(
        outcome.stderr.contains(REFUSAL),
        refused,
        "{context}\n{}",
        outcome.stderr
    );
    outcome
}

/// A refused `mergeConfig` base is reported whatever consumes the merged fields: a project that
/// sets everything itself, or `extends: false`, discards the inherited values the refusal was
/// first recorded in.
#[test]
fn an_outside_merge_base_is_reported_even_when_its_fields_are_discarded() {
    let layout = layout();
    move_tests_into_pkg(&layout);
    let base = "export default { test: { globals: true } };\n";
    write(&layout.outside, "base.ts", base);
    write(&layout.root, "shared/base.ts", base);
    let merged = |specifier: &str| {
        format!(
            "import {{ mergeConfig }} from 'vitest/config';\nimport base from '{specifier}';\nexport default mergeConfig(base, "
        )
    };
    for (specifier, refused) in [("../outside/base", true), ("./shared/base", false)] {
        let _ = fs::remove_file(layout.root.join("pkg/vitest.config.ts"));
        let head = merged(specifier);
        root_merge_control(&layout.root, &head, specifier, refused);
        let head = merged(&format!("../{specifier}"));
        project_merge_control(&layout.root, &head, specifier, refused);
        // The same file found by a `glob.sync` project list.
        write(
            &layout.root,
            "vitest.config.ts",
            "import { glob } from 'glob';\nexport default { test: { projects: glob.sync('./pkg/vitest.config.ts') } };\n",
        );
        assert_refusal_matches(
            &layout.root,
            refused,
            &format!("glob project list, {specifier}"),
        );
        // The same file as an `extends` target.
        write(
            &layout.root,
            "vitest.config.ts",
            &format!(
                "export default {{ test: {{ projects: [{{ extends: './pkg/vitest.config.ts', test: {{ {EXPLICIT_SETTINGS} }} }}] }} }};\n"
            ),
        );
        assert_refusal_matches(
            &layout.root,
            refused,
            &format!("extends target, {specifier}"),
        );
    }
}

/// A file project retains the refusal of its own merge base.
fn project_merge_control(root: &Path, head: &str, specifier: &str, refused: bool) {
    // A project config file whose own base is refused, and the project sets every field.

    write(
        root,
        "pkg/vitest.config.ts",
        &format!("{head}{{ test: {{ {EXPLICIT_SETTINGS} }} }});\n"),
    );
    write(
        root,
        "vitest.config.ts",
        "export default { test: { projects: ['./pkg/vitest.config.ts'] } };\n",
    );
    assert_refusal_matches(root, refused, &format!("project file, {specifier}"));
}

/// A root merge refusal remains visible even when the project discards inherited fields.
fn root_merge_control(root: &Path, head: &str, specifier: &str, refused: bool) {
    // The root config's own base, with an inline project that discards what it inherited.
    write(
            root,
            "vitest.config.ts",
            &format!(
                "{head}{{ test: {{ projects: [{{ extends: false, test: {{ {EXPLICIT_SETTINGS} }} }}] }} }});\n"
            ),
        );
    let outcome = assert_refusal_matches(root, refused, &format!("root config, {specifier}"));
    assert!(outcome.incomplete || !refused, "root config, {specifier}");
}

/// A `mergeConfig` base spelled outside the tree is refused whether or not the file exists; one
/// that is missing inside the tree is not a refusal.
#[test]
fn a_missing_merge_base_is_refused_when_it_is_spelled_outside_the_tree() {
    let layout = layout();
    for (specifier, refused) in [
        ("../outside/missing.ts", true),
        ("./shared/missing.ts", false),
    ] {
        write(
            &layout.root,
            "vitest.config.ts",
            &format!(
                "import {{ mergeConfig }} from 'vitest/config';\nimport base from '{specifier}';\nexport default mergeConfig(base, {{ test: {{ projects: [{{ extends: false, test: {{ name: 'local' }} }}] }} }});\n"
            ),
        );
        let outcome = run(&layout.root);
        assert_eq!(
            outcome.stderr.contains(REFUSAL),
            refused,
            "{specifier}\n{}",
            outcome.stderr
        );
        assert!(outcome.incomplete || !refused, "{specifier}");
    }
}
