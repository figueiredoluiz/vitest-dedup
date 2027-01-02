//! Owned exclusion scenarios.
use super::*;

/// A runner the analyzer cannot expand leaves the one test its call registers out as
/// `registered-elsewhere`, whatever stopped the expansion: a refused option, a second missing
/// helper, recursion, effects in two nested helpers, a default export, module setup or a mock.
#[test]
pub(super) fn a_runner_that_is_not_expanded_leaves_its_test_registered_elsewhere() {
    let runner = |helper: &str| format!("import {{ test, expect }} from 'vitest';\n{helper}");
    let shapes: [Vec<(&str, String)>; 6] = [
        vec![
            ("helpers/opts.ts", OPTS_HELPER.to_owned()),
            ("case.test.ts", "import { run } from './helpers/opts';\nimport { missing } from './helpers/missing';\nrun();\nmissing();\n".to_owned()),
        ],
        vec![
            ("helpers/rec.ts", runner("export function run() { run(); test('x', () => { expect(1).toBe(1); }); }\n")),
            ("case.test.ts", "import { run } from './helpers/rec';\nrun();\n".to_owned()),
        ],
        vec![
            ("helpers/a.ts", "import { test } from 'vitest';\nexport async function a() { test('a', () => {}); }\n".to_owned()),
            ("helpers/b.ts", "import { test } from 'vitest';\nexport function b(x) { x = 1; test('b', () => {}); }\n".to_owned()),
            ("helpers/wrap.ts", "import { a } from './a';\nimport { b } from './b';\nexport function run() { a(); b(0); }\n".to_owned()),
            ("case.test.ts", "import { run } from './helpers/wrap';\nrun();\n".to_owned()),
        ],
        vec![
            ("helpers/defexp.ts", runner("let run = () => { test('inside', () => { expect(1).toBe(1); }); };\nexport default run;\n")),
            ("case.test.ts", "import run from './helpers/defexp';\nrun();\n".to_owned()),
        ],
        vec![
            ("helpers/setup.ts", runner("globalThing();\nexport function run() { test('inside', () => { expect(1).toBe(1); }); }\n")),
            ("case.test.ts", "import { run } from './helpers/setup';\nrun();\n".to_owned()),
        ],
        vec![
            ("helpers/opts.ts", OPTS_HELPER.to_owned()),
            ("case.test.ts", "import { vi } from 'vitest';\nimport { run } from './helpers/opts';\nvi.mock('./helpers/opts');\nrun();\n".to_owned()),
        ],
    ];
    for files in shapes {
        let files: Vec<(&str, &str)> = files
            .iter()
            .map(|(path, text)| (*path, text.as_str()))
            .collect();
        scenario(&files, &[], &[nested_runner("case.test.ts")]);
    }
}

/// A file the analyzer refuses as a whole, or whose imported helper does not parse, is listed
/// with the refusal's own code.
#[test]
pub(super) fn file_level_refusals_are_listed_with_their_own_code() {
    let big = format!(
        "import {{ test }} from 'vitest';\n// {}\ntest('b', () => {{}});\n",
        "0".repeat(8 * 1024 * 1024 + 10)
    );
    for (files, expected) in [
        (
            vec![
                ("helpers/bad.ts", "export const = ;\n"),
                ("case.test.ts", "import { test, expect } from 'vitest';\nimport { x } from './helpers/bad';\ntest('a', () => { expect(x).toBe(1); });\n"),
            ],
            Expect { path: "case.test.ts", reason: "helper-export-unreadable", others: &[], excluded: 0, total: 1 },
        ),
        (
            vec![("case.test.ts", "import { test } from 'vitest';\ntest('a', () => { let = ; });\n")],
            Expect { path: "case.test.ts", reason: "parse-error", others: &[], excluded: 0, total: 0 },
        ),
        (
            vec![("case.test.ts", big.as_str())],
            Expect { path: "case.test.ts", reason: "file-too-large", others: &[], excluded: 0, total: 0 },
        ),
    ] {
        scenario(&files, &[], &[expected]);
    }
}

/// A file whose imports reach two distinct helpers through namespace re-exports has no load
/// counted for either, and is listed under the code of a helper whose exports could not be read.
/// Its own tests are still compared, so the listing excludes none of them. One helper behind one
/// route is loaded instead: its registration is left out as every module load's is, and the
/// entry of a withheld load is absent.
#[test]
pub(super) fn two_helpers_behind_namespace_reexports_are_listed_without_excluding_a_test() {
    // The clean control sits beside the case, so a listing of the wrong file fails.
    fn project(files: &[(&str, &str)]) -> Run {
        let directory = tempfile::tempdir().unwrap();
        write(directory.path(), "clean.test.ts", CLEAN);
        for (name, contents) in files {
            write(directory.path(), name, *contents);
        }
        analyze(directory.path(), &[])
    }
    let helper = include_str!("../../fixtures/oracle/conditional-namespace-load/helper.ts");
    let helper2 = helper.replace("selected helper case", "selected helper2 case");
    let case = |routes: &str| {
        format!(
            "import {{ expect, test }} from 'vitest';\n{routes}\ntest('a', () => expect(1).toBe(1));\n"
        )
    };
    let both = case("import './barrel'\nimport './other-barrel'");
    let run = project(&[
        ("barrel.ts", "export * as helper from './helper';"),
        ("other-barrel.ts", "export * as helper2 from './helper2';"),
        ("helper.ts", helper),
        ("helper2.ts", helper2.as_str()),
        ("case.test.ts", both.as_str()),
    ]);
    assert_listed(
        &run,
        &[Expect {
            path: "case.test.ts",
            reason: "helper-export-unreadable",
            others: &[],
            excluded: 0,
            total: 1,
        }],
    );
    assert_eq!(
        run.json["excludedFiles"][0]["detail"],
        "a file reaches more than one conditional registration helper and at least one of them only through a re-export that records no load, so the registrations the analyzer could not establish are not counted"
    );

    // One helper behind one route is loaded, so its registration is left out as a module load's,
    // under that code alone, while the file's own test is compared.
    let one = case("import './barrel'");
    let run = project(&[
        ("barrel.ts", "export * as helper from './helper';"),
        ("helper.ts", helper),
        ("case.test.ts", one.as_str()),
    ]);
    assert_listed(
        &run,
        &[Expect {
            path: "case.test.ts",
            reason: "registered-elsewhere",
            others: &[],
            excluded: 1,
            total: 2,
        }],
    );
}

/// The public report distinguishes a tracking overflow from a missing namespace load.
#[test]
pub(super) fn conditional_provider_overflow_is_reported_by_the_cli() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let helper = include_str!("../../fixtures/oracle/conditional-namespace-load/helper.ts");
    let imports: Vec<_> = (0..257)
        .map(|index| {
            write(root, &format!("helper{index}.ts"), helper);
            format!("import './helper{index}';")
        })
        .collect();
    // Discovery reads the warm files first. Each group fits within the cold import budget.
    for (index, group) in imports.chunks(32).enumerate() {
        write(root, &format!("warm{index}.test.ts"), group.join("\n"));
    }
    write(
        root,
        "z-overflow.test.ts",
        format!("{CLEAN}\n{}", imports.join("\n")),
    );

    let report: Value = serde_json::from_str(&json_report(root, &[])).unwrap();
    let entry = report["excludedFiles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["path"] == "z-overflow.test.ts")
        .expect("the overflow file is listed");
    assert_eq!(entry["testsTotal"], 258);
    assert_eq!(entry["testsExcluded"], 257);
    assert_eq!(entry["reason"], "helper-export-unreadable");
    assert_eq!(
        entry["detail"],
        "conditional registration helper tracking exceeded its limit, so the number of registrations that could not be established is unknown"
    );
}

/// A test can have an unreadable mock factory and an unreadable fixture at once: both are listed.
#[test]
pub(super) fn independent_context_reasons_are_both_listed() {
    scenario(
        &[
            ("helpers/factory.ts", "export const factory = () => ({});\nexport const makeDb = () => 1;\n"),
            (
                "both.test.ts",
                "import { test as base, expect, vi } from 'vitest';\nimport { factory, makeDb } from './helpers/factory';\nvi.mock('./helpers/dep', factory);\nconst test = base.extend({ db: makeDb() });\ntest('a', ({ db }) => { expect(db).toBe(1); });\n",
            ),
        ],
        &[],
        &[Expect { path: "both.test.ts", reason: "mock-factory-unreadable", others: &["fixture-unreadable", "registered-elsewhere"], excluded: 1, total: 1 }],
    );
}

/// A helper refusal explains the generic fallback, but not a test's own unreadable mock factory.
#[test]
pub(super) fn an_unreadable_mock_factory_is_listed_beside_a_helper_refusal() {
    let expected = Expect {
        path: "mixed.test.ts",
        reason: "mock-factory-unreadable",
        others: &["registered-elsewhere"],
        excluded: 2,
        total: 2,
    };
    scenario(
        &[
            ("helpers/factory.ts", "export const factory = () => ({});\n"),
            ("helpers/rec.ts", "import { test, expect } from 'vitest';\nexport function run() { run(); test('x', () => { expect(1).toBe(1); }); }\n"),
            (
                "mixed.test.ts",
                "import { test, expect, vi } from 'vitest';\nimport { factory } from './helpers/factory';\nimport { run } from './helpers/rec';\nvi.mock('./helpers/dep', factory);\nrun();\ntest('a', () => { expect(1).toBe(1); });\n",
            ),
        ],
        &[],
        &[expected],
    );
}

/// A skip that stands on unreadable project configuration is listed, unlike a deliberate one.
#[test]
pub(super) fn a_file_skipped_because_project_config_is_unreadable_is_listed() {
    scenario_with_exit(
        &[
            (".vitest-dedup.json", r#"{"include":["src/**/*.ts"]}"#),
            (
                "vitest.config.ts",
                "export default { test: { globals: false, include: chooseIncludes() } };\n",
            ),
            (
                "src/a.ts",
                "import { test } from 'vitest';\ntest('a', () => {});\n",
            ),
        ],
        &[],
        &[Expect {
            path: "src/a.ts",
            reason: "project-config-unreadable",
            others: &[],
            excluded: 0,
            total: 0,
        }],
        &[2],
    );
}
