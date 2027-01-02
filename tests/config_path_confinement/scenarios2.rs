//! Owned configuration confinement scenarios.
use super::*;

/// A `mergeConfig` base that cannot be read is reported, not only one that is refused: the chain
/// through it is unknown, and a project that discards what it inherits must not hide that.
#[test]
fn an_unreadable_merge_base_in_a_chain_is_reported_when_a_project_discards_it() {
    let layout = layout();
    write(&layout.outside, "base.ts", "export default {};\n");
    write(&layout.root, "inbase.ts", "export default {};\n");
    write(
        &layout.root,
        "vitest.config.ts",
        "import { mergeConfig } from 'vitest/config';\nimport middle from './middle.ts';\nexport default mergeConfig(middle, { test: { projects: [{ extends: false, test: { name: 'local' } }] } });\n",
    );
    for specifier in ["../outside/base.ts", "./inbase.ts"] {
        // A non-literal `test` makes the middle config unreadable whatever it extends.
        write(
            &layout.root,
            "middle.ts",
            &format!(
                "import {{ mergeConfig }} from 'vitest/config';\nimport b from '{specifier}';\nconst settings = {{}};\nexport default mergeConfig(b, {{ test: settings }});\n"
            ),
        );
        let outcome = run(&layout.root);
        assert!(
            outcome.incomplete && outcome.stderr.contains("middle.ts"),
            "{specifier}\n{}",
            outcome.stderr
        );
    }
}

/// An `extends` the scan cannot follow is reported as a refused one is, whatever the project sets.
#[test]
fn an_unfollowable_extends_is_reported_even_when_the_project_sets_everything_itself() {
    let layout = layout();
    write(&layout.outside, "base.ts", "export default {};\n");
    write(
        &layout.root,
        "middle.ts",
        "import { mergeConfig } from 'vitest/config';\nimport b from '../outside/base.ts';\nconst settings = {};\nexport default mergeConfig(b, { test: settings });\n",
    );
    for extends in ["'./middle.ts'", "someBase"] {
        write(
            &layout.root,
            "vitest.config.ts",
            &format!(
                "export default {{ test: {{ projects: [{{ extends: {extends}, test: {{ {EXPLICIT_SETTINGS} }} }}] }} }};\n"
            ),
        );
        let outcome = run(&layout.root);
        assert!(outcome.incomplete, "{extends}\n{}", outcome.stderr);
        assert!(
            outcome.stderr.contains("extends"),
            "{extends}: no reason on stderr\n{}",
            outcome.stderr
        );
    }
}

/// A nested configuration with a refused base is reported even when the tests it governs are
/// never emitted: the report names the refusal, not only the tests it excluded.
#[test]
fn a_nested_config_with_an_outside_base_is_reported_without_any_test_to_exclude() {
    let layout = layout();
    write(
        &layout.outside,
        "base.ts",
        "export default { test: { environment: 'node' } };\n",
    );
    write(
        &layout.root,
        "pkg/vitest.config.ts",
        "import { mergeConfig } from 'vitest/config';\nimport base from '../../outside/base';\nexport default mergeConfig(base, { test: {} });\n",
    );
    write(
        &layout.root,
        "pkg/empty.test.ts",
        "import { test } from 'vitest';\ntest.each([])('empty', () => {});\n",
    );
    let outcome = run(&layout.root);
    assert!(outcome.incomplete, "{}", outcome.stderr);
    assert!(
        outcome.stderr.contains(REFUSAL),
        "no refusal on stderr\n{}",
        outcome.stderr
    );
}

/// A `mergeConfig` base import is confined; one folding back inside is kept.
#[test]
fn merge_config_imports_outside_the_root_are_refused() {
    let layout = layout();
    let base = "export default { test: { include: ['**/*.test.ts'] } };\n";
    write(&layout.outside, "base.ts", base);
    write(&layout.root, "shared/base.ts", base);
    for specifier in ["../outside/base", "./shared/../../outside/base"] {
        write(
            &layout.root,
            "vitest.config.ts",
            &format!(
                "import {{ mergeConfig }} from 'vitest/config';\nimport base from '{specifier}';\nexport default mergeConfig(base, {{ test: {{ name: 'merged' }} }});\n"
            ),
        );
        assert_refused(&run(&layout.root), specifier);
    }
    for specifier in ["./shared/base", "./shared/../shared/base"] {
        write(
            &layout.root,
            "vitest.config.ts",
            &format!(
                "import {{ mergeConfig }} from 'vitest/config';\nimport base from '{specifier}';\nexport default mergeConfig(base, {{ test: {{ name: 'merged' }} }});\n"
            ),
        );
        assert_kept(&run(&layout.root), specifier);
    }
}

/// An inline project's `root`/`dir` is confined; one folding back inside is kept.
#[test]
fn project_root_and_dir_outside_the_root_are_refused() {
    let layout = layout();
    move_tests_into_pkg(&layout);
    write(&layout.outside, "keep.txt", "");
    let absolute = js(&layout.outside);
    for key in ["root", "dir"] {
        for declared in ["../outside", absolute.as_str()] {
            write(
                &layout.root,
                "vitest.config.ts",
                &format!(
                    "export default {{ test: {{ projects: [{{ test: {{ name: 'p', {key}: '{declared}' }} }}] }} }};\n"
                ),
            );
            assert_refused(&run(&layout.root), declared);
        }
        for declared in ["./pkg", "./pkg/../pkg"] {
            write(
                &layout.root,
                "vitest.config.ts",
                &format!(
                    "export default {{ test: {{ projects: [{{ test: {{ name: 'p', {key}: '{declared}' }} }}] }} }};\n"
                ),
            );
            assert_kept(&run(&layout.root), declared);
        }
    }
}

/// A tsconfig `paths` alias is confined; one that stays inside resolves its helpers.
#[test]
fn tsconfig_paths_outside_the_root_are_refused() {
    let layout = layout();
    fs::remove_file(layout.root.join("arith.test.ts")).unwrap();
    let helper = "import { expect } from 'vitest'\nexport function check(value: number) {\n  const doubled = value * 2\n  expect(doubled).toBe(6)\n}\n";
    write(&layout.outside, "check.ts", helper);
    write(&layout.root, "helpers/check.ts", helper);
    let tests = "import { test } from 'vitest'\nimport { check } from '@h/check'\n\
test('doubles three', () => { check(3) })\ntest('doubles three again', () => { check(3) })\n";
    write(&layout.root, "doubles.test.ts", tests);
    let config = |target: &str| {
        format!(
            "{{ \"compilerOptions\": {{ \"baseUrl\": \".\", \"paths\": {{ \"@h/*\": [\"{target}\"] }} }} }}\n"
        )
    };
    write(&layout.root, "tsconfig.json", &config("../outside/*"));
    // The binary canonicalizes its root, which is a verbatim `\\?\` path on Windows, and the
    // same alias confinement contract applies to every platform.
    assert_refused(&run(&layout.root), "tsconfig paths out");
    write(&layout.root, "tsconfig.json", &config("helpers/*"));
    assert_kept(&run(&layout.root), "tsconfig paths in");
}

/// A relative import that leaves the root is not configuration and keeps resolving.
#[test]
fn a_relative_import_outside_the_root_is_not_refused() {
    let layout = layout();
    fs::remove_file(layout.root.join("arith.test.ts")).unwrap();
    write(
        &layout.outside,
        "check.ts",
        "import { expect } from 'vitest'\nexport function check(value: number) {\n  expect(value * 2).toBe(6)\n}\n",
    );
    write(
        &layout.root,
        "doubles.test.ts",
        "import { test } from 'vitest'\nimport { check } from '../outside/check'\n\
test('doubles three', () => { check(3) })\ntest('doubles three again', () => { check(3) })\n",
    );
    assert_kept(&run(&layout.root), "relative import");
}

/// The analysis root's own configuration file is judged by where it points: a symlink out of the
/// tree is refused, one to a file inside is read.
#[test]
#[cfg_attr(windows, ignore = "requires Windows symlink privileges")]
fn a_root_configuration_symlinked_out_of_the_tree_is_refused() {
    let layout = layout();
    // An outside configuration that would take effect if it were read: it narrows `include` so the
    // root's tests are no longer discovered.
    write(
        &layout.outside,
        "base.ts",
        "export default { test: { include: ['**/*.nomatch.ts'] } };\n",
    );
    write(
        &layout.root,
        "shared.config.ts",
        "export default { test: { environment: 'node' } };\n",
    );
    let config = layout.root.join("vitest.config.ts");
    symlink(&layout.outside.join("base.ts"), &config);
    assert_refused(&run(&layout.root), "root config symlinked out");

    fs::remove_file(&config).unwrap();
    symlink(&layout.root.join("shared.config.ts"), &config);
    assert_kept(&run(&layout.root), "root config symlinked within the tree");
}

/// The legacy workspace file is confined the same way as the root configuration.
#[test]
#[cfg_attr(windows, ignore = "requires Windows symlink privileges")]
fn a_workspace_file_symlinked_out_of_the_tree_is_refused() {
    let layout = layout();
    write(&layout.outside, "workspace.ts", "export default ['pkg'];\n");
    symlink(
        &layout.outside.join("workspace.ts"),
        &layout.root.join("vitest.workspace.ts"),
    );
    assert_refused(&run(&layout.root), "workspace file symlinked out");
}
