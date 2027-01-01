//! Regression controls for namespace config.
use super::*;

/// Owned cases for the wrapper cases matrix.
pub(super) const WRAPPER_CASES: [(&str, &str, usize); 7] = [
    (
        r#"{"name":"vite","type":"module","exports":"./wrapper.mjs"}"#,
        "import { defineConfig } from 'vite';\nexport default defineConfig({});",
        0,
    ),
    (
        r#"{"name":"vitest","type":"module","exports":{"./config":"./wrapper.mjs"}}"#,
        "import { defineConfig } from 'vitest/config';\nexport default defineConfig({});",
        0,
    ),
    (
        r#"{"name":"owned-project","type":"module","devDependencies":{"vite":"npm:owned-wrapper@1.0.0"}}"#,
        "import { defineConfig } from 'vite';\nexport default defineConfig({});",
        0,
    ),
    (
        r#"{"name":"owned-project","type":"module","devDependencies":{"vite":"fork.tar"}}"#,
        "import { defineConfig } from 'vite';\nexport default defineConfig({});",
        0,
    ),
    (
        r#"{"name":"owned-project","type":"module","devDependencies":{"vite":"fork.TGZ"}}"#,
        "import { defineConfig } from 'vite';\nexport default defineConfig({});",
        0,
    ),
    (
        r#"{"name":"owned-project","type":"module","devDependencies":{"vite":"fork.TaR.Gz"}}"#,
        "import { defineConfig } from 'vite';\nexport default defineConfig({});",
        0,
    ),
    (
        r#"{"name":"owned-project","type":"module","devDependencies":{"vite":"^8.3.4"}}"#,
        "import { defineConfig } from 'vite';\nexport default defineConfig({});",
        1,
    ),
];

/// The original nested conditional registration source.
pub(super) const NESTED_CONDITIONAL_ROOT: &str = "import { expect, test } from 'vitest';\n\
                  import '../barrel'\n\
                  test('conditional namespace left', () => expect(11).toBe(11));\n\
                  test('conditional namespace right', () => expect(11).toBe(11));";

/// Check the assert config suffixes regression control.
pub(super) fn assert_config_suffixes(root: &str, helper: &str) {
    for (name, config, loads) in [
        ("vitest.config.mts", "'use strict';\nexport default {};", 1),
        (
            "vitest.config.cts",
            "export default { test: { isolate: true } };",
            1,
        ),
        (
            "vitest.config.cts",
            "import { defineConfig } from 'vitest/config';\n\
             export default defineConfig({ test: { isolate: true } });",
            1,
        ),
        (
            "vitest.config.cjs",
            "export default { test: { isolate: true } };",
            0,
        ),
    ] {
        assert_configured_conditional_namespace_route(
            &[
                ("conditional.test.ts", root),
                ("barrel.ts", "export * as helper from './helper';"),
                ("helper.ts", helper),
                (name, config),
            ],
            loads,
        );
    }
}

/// Check the assert inherited configurations regression control.
pub(super) fn assert_inherited_configurations(helper: &str) {
    // A configuration above the test file governs it as well, and a workspace resolves
    // isolation per member.
    let nested = NESTED_CONDITIONAL_ROOT;
    let governed = |config: (&str, &str)| {
        let files = [
            ("tests/conditional.test.ts", nested),
            ("barrel.ts", "export * as helper from './helper';"),
            ("helper.ts", helper),
            config,
        ];
        let [corpus] = corpora(&files, &["tests/conditional.test.ts"])
            .try_into()
            .unwrap();
        assert_conditional_namespace_corpus("tests/conditional.test.ts", corpus, 0);
    };
    governed((
        "vitest.config.ts",
        "export default { test: { isolate: false } }",
    ));
    governed(("vitest.workspace.ts", "[]"));
    governed(("vitest.projects.json", "[]"));
    // A configuration above the test file that proves isolation admits the load.
    let files = [
        ("tests/conditional.test.ts", nested),
        ("barrel.ts", "export * as helper from './helper';"),
        ("helper.ts", helper),
        ("vitest.config.ts", "export default {}"),
    ];
    let [corpus] = corpora(&files, &["tests/conditional.test.ts"])
        .try_into()
        .unwrap();
    assert_conditional_namespace_corpus("tests/conditional.test.ts", corpus, 1);
}

/// Check the assert config analysis root regression control.
pub(super) fn assert_config_analysis_root(helper: &str) {
    // A configuration above the analysis root is not this analysis's to read: one there
    // withholds the proof, though the same file inside the root proves it.
    let local = "import { expect, test } from 'vitest';\n\
                 import './barrel'\n\
                 test('conditional namespace left', () => expect(11).toBe(11));\n\
                 test('conditional namespace right', () => expect(11).toBe(11));";
    for (config, loads) in [("vitest.config.ts", 0), ("tests/vitest.config.ts", 1)] {
        let [corpus] = runs_under(
            "tests",
            &[
                ("tests/conditional.test.ts", local),
                ("tests/barrel.ts", "export * as helper from './helper';"),
                ("tests/helper.ts", helper),
                (config, "export default {}"),
            ],
            &[&["conditional.test.ts"]],
        )
        .remove(0)
        .try_into()
        .unwrap();
        assert_conditional_namespace_corpus("conditional.test.ts", corpus, loads);
    }
}

/// Check the assert symlink configuration regression control.
pub(super) fn assert_symlink_configuration(helper: &str) {
    let nested = NESTED_CONDITIONAL_ROOT;
    // Nothing but a regular file is a configuration: a symbolic link of that name, even to a
    // file of the project that proves isolation, proves nothing.
    let dir = tempfile::tempdir().unwrap();
    for (path, source) in [
        ("tests/conditional.test.ts", nested),
        ("barrel.ts", "export * as helper from './helper';"),
        ("helper.ts", helper),
        ("shared.ts", "export default {}"),
    ] {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }
    if !crate::confine::try_symlink(
        &dir.path().join("shared.ts"),
        &dir.path().join("vitest.config.ts"),
    ) {
        return;
    }
    let path = dir.path().join("tests/conditional.test.ts");
    let corpus = file(
        &path,
        &fs::read_to_string(&path).unwrap(),
        Setting::vitest5(dir.path()),
        &mut Run::default(),
    )
    .unwrap();
    assert_conditional_namespace_corpus("tests/conditional.test.ts", corpus, 0);
}
