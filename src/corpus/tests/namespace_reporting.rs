//! Corpus regression controls.
use super::*;

/// Distinct helpers behind namespace routes withhold the load and report what they did not read.
#[test]
fn multiple_conditional_providers_withhold_the_load_and_are_reported() {
    let helper = include_str!("../../../fixtures/oracle/conditional-namespace-load/helper.ts");
    let helper2 = helper.replace("selected helper case", "selected helper2 case");
    // The first file is the test file: its two direct tests, `loads` more, and the report
    // only when `reported`.

    assert_namespace_provider_stars(helper, &helper2);
    assert_provider_dependency_refusals(helper, &helper2);
    assert_provider_transform_refusals(helper, &helper2);
    assert_mocked_provider_reports(helper, &helper2);
    assert_provider_project_isolation(helper, &helper2);
    assert_linked_provider_transform(helper, &helper2);
}

/// Expected context refusals retain the exact independent duplicate control.
fn assert_provider_report(files: &[(&str, &str)], loads: usize, reported: bool) {
    let test = files[0].0;
    let [corpus] = corpora(files, &[test]).try_into().unwrap();
    assert_eq!(
        corpus.context_refusals,
        if reported {
            vec![Exclusion::MultipleConditionalLoads]
        } else {
            Vec::new()
        },
        "{test}"
    );
    assert_conditional_namespace_corpus(test, corpus, loads);
}

const BARREL: &str = "export * as helper from './helper';";
const SECOND: &str = "export * as other from './helper2';";

/// The two conditional provider routes and their owned helper sources.
fn provider_reach<'a>(helper: &'a str, helper2: &'a str) -> [(&'static str, &'a str); 4] {
    // A barrel that namespace-re-exports the first helper, a second one for the other, the helpers.
    [
        ("barrel.ts", BARREL),
        ("second.ts", SECOND),
        ("helper.ts", helper),
        ("helper2.ts", helper2),
    ]
}

/// Check the assert namespace provider stars regression control.
fn assert_namespace_provider_stars(helper: &str, helper2: &str) {
    // One barrel with two namespace stars, two imports, or a star the test file declares.
    for (barrel, tail) in [
        (
            "export * as a from './helper'; export * as b from './helper2';",
            "",
        ),
        (BARREL, "import './second'"),
        (BARREL, "export * from './second'"),
    ] {
        let root = conditional_root(&format!("import './barrel'\n{tail}"));
        let files = [
            ("conditional.test.ts", root.as_str()),
            ("barrel.ts", barrel),
            ("second.ts", SECOND),
            ("helper.ts", helper),
            ("helper2.ts", helper2),
        ];
        assert_provider_report(&files, 0, true);
    }
}

/// Check the assert provider dependency refusals regression control.
fn assert_provider_dependency_refusals(helper: &str, helper2: &str) {
    // A dependency that reaches one helper by a direct import and the other by a namespace
    // star brings both: the load of its own import stands, and the helper behind the star is
    // reported.
    let dep = conditional_root("import './barrel'\nimport './dep'");
    assert_provider_report(
        &[
            ("conditional.test.ts", dep.as_str()),
            ("barrel.ts", BARREL),
            (
                "dep.ts",
                "import './helper2'; export * as helper from './helper';",
            ),
            ("helper.ts", helper),
            ("helper2.ts", helper2),
        ],
        1,
        true,
    );
    // An import the analyzer cannot prove withholds the whole route, as every unproved import
    // does: nothing is loaded, and what that dependency reaches behind a namespace star counts
    // toward nothing, so nothing is reported either.
    let unsafe_dep = conditional_root("import './barrel'\nimport './unsafe'");
    assert_provider_report(
        &[
            ("conditional.test.ts", unsafe_dep.as_str()),
            ("barrel.ts", BARREL),
            (
                "unsafe.ts",
                "import { vi } from 'vitest';\n\
                 export function later() { vi.mock('./x', () => ({})); }\n\
                 export * as other from './helper2';",
            ),
            ("helper.ts", helper),
            ("helper2.ts", helper2),
        ],
        0,
        false,
    );
}

/// Check the assert provider transform refusals regression control.
fn assert_provider_transform_refusals(helper: &str, helper2: &str) {
    let reach = provider_reach(helper, helper2);
    // The report needs the test file's own transform proved, as the load does: a broken
    // configuration local to the test file can stop collection before either helper runs, and
    // a nearer configuration of the test file's own does not hide a broken ancestor.
    let broken = r#"{"extends":"./missing.json"}"#;
    let nested = conditional_root("import '../barrel'\nimport '../second'");
    for configs in [
        &[("tests/tsconfig.json", broken)][..],
        &[("tsconfig.json", broken), ("tests/tsconfig.json", "{}")][..],
    ] {
        let mut files = vec![("tests/conditional.test.ts", nested.as_str())];
        files.extend(reach);
        files.extend(configs.iter().copied());
        assert_provider_report(&files, 0, false);
    }

    // A route made only of stars the test file declares needs the same proof.
    let stars = conditional_root("export * from '../helper'\nexport * from '../second'");
    for (config, reported) in [(Some(broken), false), (Some("{}"), true), (None, true)] {
        let mut files = vec![("tests/conditional.test.ts", stars.as_str())];
        files.extend(reach[1..].iter().copied());
        files.extend(config.map(|text| ("tests/tsconfig.json", text)));
        assert_provider_report(&files, 0, reported);
    }
}

/// Check the assert mocked provider reports regression control.
fn assert_mocked_provider_reports(helper: &str, helper2: &str) {
    let reach = provider_reach(helper, helper2);
    // A file that mocks a module does not report: whether the mocked import still evaluates
    // the module it names is not read, so the tests that did not run are not established.
    let mocked = "import { expect, test, vi } from 'vitest';\n\
                  vi.mock('./barrel', () => ({}));\n\
                  vi.mock('./second', () => ({}));\n\
                  import './barrel'\nimport './second'\n\
                  test('conditional namespace left', () => expect(11).toBe(11));\n\
                  test('conditional namespace right', () => expect(11).toBe(11));";
    let mut files = vec![("conditional.test.ts", mocked)];
    files.extend(reach);
    assert_provider_report(&files, 0, false);
    // A file with a mock where it is written proves no dependency, so it reports nothing
    // either, whatever its imports reach.
    let in_place = "import { expect, test, vi } from 'vitest';\n\
                    function later() { vi.mock('./x', () => ({})); }\n\
                    import './barrel'\nimport './second'\n\
                    test('conditional namespace left', () => expect(11).toBe(11));\n\
                    test('conditional namespace right', () => expect(11).toBe(11));";
    let mut files = vec![("conditional.test.ts", in_place)];
    files.extend(reach);
    let [corpus] = corpora(&files, &["conditional.test.ts"])
        .try_into()
        .unwrap();
    assert!(
        !corpus
            .context_refusals
            .contains(&Exclusion::MultipleConditionalLoads),
        "{:?}",
        corpus.context_refusals
    );
}

/// Check the assert provider project isolation regression control.
fn assert_provider_project_isolation(helper: &str, helper2: &str) {
    let reach = provider_reach(helper, helper2);
    // The project's configuration gates the report as it gates the load: where it proves no
    // module registry per test file, a setup file can mock both helpers and nothing is claimed.
    let two = conditional_root("import './barrel'\nimport './second'");
    for (config, reported) in [
        ("export default {}", true),
        (
            "export default { test: { setupFiles: ['./setup.ts'] } }",
            false,
        ),
        ("export default { test: { isolate: false } }", false),
    ] {
        let mut files = vec![("conditional.test.ts", two.as_str())];
        files.extend(reach);
        files.push(("vitest.config.ts", config));
        assert_provider_report(&files, 0, reported);
    }
}

/// Check the assert linked provider transform regression control.
fn assert_linked_provider_transform(helper: &str, helper2: &str) {
    // The report needs the test file's own transform proved, as a recorded load does. A symbolic
    // link of that configuration's name resolves for imports and is no regular file: both routes
    // are admitted, so only the root's own check withholds the report here.
    let dir = tempfile::tempdir().unwrap();
    let nested = conditional_root("import '../barrel'\nimport '../second'");
    for (path, source) in [
        ("tests/conditional.test.ts", nested.as_str()),
        ("barrel.ts", BARREL),
        ("second.ts", SECOND),
        ("helper.ts", helper),
        ("helper2.ts", helper2),
        ("shared.json", "{}"),
    ] {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }
    if !crate::confine::try_symlink(
        &dir.path().join("shared.json"),
        &dir.path().join("tests/tsconfig.json"),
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
    assert_eq!(
        corpus.context_refusals,
        Vec::<Exclusion>::new(),
        "{:?}",
        corpus.context_refusals
    );
    assert_conditional_namespace_corpus("tests/conditional.test.ts", corpus, 0);
}
