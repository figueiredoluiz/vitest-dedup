//! Corpus regression controls.
use super::*;

/// A helper that several imports reach is one provider: a registry evaluates a module once, so
/// the load is recorded at the first import that evaluates it and nowhere else.
#[test]
fn provider_identity_counts_a_shared_helper_once() {
    let helper = include_str!("../../../fixtures/oracle/conditional-namespace-load/helper.ts");
    let helper2 = helper.replace("selected helper case", "selected helper2 case");
    for (imports, files, lines) in repeated_provider_cases()
        .into_iter()
        .chain(distinct_provider_cases(helper, &helper2))
    {
        assert_provider_identity(imports, files, lines);
    }

    assert_ambiguous_provider_route(helper, &helper2);
}

/// A relay that registers its own test and namespace-re-exports a conditional helper forwards
/// both: its eager load, and the helper behind the namespace star.
#[test]
fn relay_forwards_its_eager_load_and_its_conditional_provider() {
    let helper = include_str!("../../../fixtures/oracle/conditional-namespace-load/helper.ts");

    // The relay's own registration and the helper it reaches through a namespace star are two
    // loads at one import.
    let corpus = relay_route("import './top'", &[]);
    assert_conditional_namespace_corpus("conditional.test.ts", corpus, 2);

    assert_repeated_relay_routes();
    let shared_registry = relay_route(
        "import './top'\nimport './relay'",
        &[(
            "vitest.config.ts",
            "export default { test: { isolate: false } }",
        )],
    );
    let lines = shared_registry
        .sites
        .iter()
        .filter(|site| site.kind == "module-load")
        .map(|site| site.line)
        .collect::<Vec<_>>();
    assert_eq!(lines, [2, 3]);
    assert_conditional_namespace_corpus("conditional.test.ts", shared_registry, 2);

    // A different helper behind a second namespace route withholds the conditional load and
    // says so, instead of admitting the one provider the relay's eager load hid.
    let corpus = relay_route(
        "import './top'\nimport './other-barrel'",
        &[
            ("other-barrel.ts", "export * as other from './helper2';"),
            ("helper2.ts", helper),
        ],
    );
    assert_eq!(
        corpus.context_refusals,
        [Exclusion::MultipleConditionalLoads]
    );
    assert_conditional_namespace_corpus("conditional.test.ts", corpus, 1);

    // The same helper behind the second route stays the relay's one provider.
    let corpus = relay_route(
        "import './top'\nimport './other-barrel'",
        &[("other-barrel.ts", "export * as helper from './helper';")],
    );
    assert!(corpus.context_refusals.is_empty());
    assert_conditional_namespace_corpus("conditional.test.ts", corpus, 2);
}

/// One provider reached repeatedly retains the first load position.
fn repeated_provider_cases() -> [ProviderCase<'static>; 5] {
    let barrel = "export * as helper from './helper';";
    [
        // Two barrels namespace-re-export the same helper: the load stands at the first.
        (
            "import './barrel'\nimport './other-barrel'",
            vec![("other-barrel.ts", barrel)],
            vec![2],
        ),
        // The same barrel is imported twice.
        ("import './barrel'\nimport './barrel'", vec![], vec![2]),
        // A direct import records the helper's load where it stands, so the namespace route adds
        // none, before or after it.
        ("import './helper'\nimport './barrel'", vec![], vec![2]),
        ("import './barrel'\nimport './helper'", vec![], vec![3]),
        // A star the test file declares reaches the same helper and records no load of its own,
        // so the barrel's load stands.
        (
            "import './barrel'\nexport * from './helper'",
            vec![],
            vec![2],
        ),
    ]
}

/// Different direct and namespace routes retain their provider identities.
fn distinct_provider_cases<'a>(helper: &'a str, helper2: &'a str) -> [ProviderCase<'a>; 4] {
    [
        // Two direct imports record both helpers, distinct or not; nothing is withheld.
        (
            "import './helper'\nimport './helper2'",
            vec![("helper2.ts", helper2)],
            vec![2, 3],
        ),
        // A direct import records the helper's load wherever it stands among the statements
        // that reach it, so a namespace route never leaves the helper unrecorded.
        (
            "import './barrel'\nimport './helper2'\nimport './helper'",
            vec![("helper2.ts", helper2)],
            vec![3, 4],
        ),
        (
            "import './helper2'\nimport './barrel'\nimport './helper'",
            vec![("helper2.ts", helper2)],
            vec![2, 4],
        ),
        // A different helper behind the second barrel is a second provider.
        (
            "import './barrel'\nimport './other-barrel'",
            vec![
                ("other-barrel.ts", "export * as other from './helper2';"),
                ("helper2.ts", helper),
            ],
            vec![],
        ),
    ]
}

/// Source imports, dependency files and expected load positions for one provider route.
type ProviderCase<'a> = (&'a str, Vec<(&'a str, &'a str)>, Vec<u32>);

/// Check the exact module loads and uncertainty for one provider route.
fn assert_provider_identity(imports: &str, files: Vec<(&str, &str)>, lines: Vec<u32>) {
    let helper = include_str!("../../../fixtures/oracle/conditional-namespace-load/helper.ts");
    let barrel = "export * as helper from './helper';";
    let mut project = vec![
        ("barrel.ts", barrel.to_owned()),
        ("helper.ts", helper.to_owned()),
    ];
    project.extend(
        files
            .into_iter()
            .map(|(path, source)| (path, source.to_owned())),
    );
    let corpus = conditional_route(conditional_root(imports), project);
    let module_loads = corpus
        .sites
        .iter()
        .filter(|site| site.kind == "module-load")
        .map(|site| site.line)
        .collect::<Vec<_>>();
    let refused = corpus.context_refusals.clone();
    let loads = lines.len();
    assert_conditional_namespace_corpus("conditional.test.ts", corpus, loads);
    assert_eq!(module_loads, lines, "{imports}");
    assert_eq!(
        refused,
        if lines.is_empty() {
            vec![Exclusion::MultipleConditionalLoads]
        } else {
            Vec::new()
        },
        "{imports}"
    );
}

/// Check the assert ambiguous provider route regression control.
fn assert_ambiguous_provider_route(helper: &str, helper2: &str) {
    let barrel = "export * as helper from './helper';";
    // An import the analyzer cannot prove unique says nothing about who registers behind it.
    // The unproved import withholds the route as every unproved import does, and the report
    // does not count the helper the analyzer's own resolution would reach through it.
    let [corpus] = corpora(
        &[
            (
                "conditional.test.ts",
                "import { expect, test } from 'vitest';\n\
                 import './barrel'\nimport './ambiguous'\n\
                 test('conditional namespace left', () => expect(11).toBe(11));\n\
                 test('conditional namespace right', () => expect(11).toBe(11));",
            ),
            ("barrel.ts", barrel),
            ("helper.ts", helper),
            ("ambiguous.ts", "export * as other from './helper2';"),
            ("ambiguous.js", "export const inert = 1;"),
            ("helper2.ts", helper2),
        ],
        &["conditional.test.ts"],
    )
    .try_into()
    .unwrap();
    assert_eq!(corpus.context_refusals, Vec::<Exclusion>::new());
    assert_conditional_namespace_corpus("conditional.test.ts", corpus, 0);
}

/// Read the relay and its forwarded conditional helper.
fn relay_route(imports: &str, files: &[(&str, &str)]) -> FileCorpus {
    let helper = include_str!("../../../fixtures/oracle/conditional-namespace-load/helper.ts");
    let mut project = vec![
        ("top.ts", "export * as relay from './relay';".to_owned()),
        (
            "relay.ts",
            "import { test } from 'vitest';\n\
                 test('relay direct case', () => {});\n\
                 export * as helper from './helper';"
                .to_owned(),
        ),
        ("helper.ts", helper.to_owned()),
    ];
    project.extend(
        files
            .iter()
            .map(|(path, source)| (*path, source.to_string())),
    );
    conditional_route(conditional_root(imports), project)
}

/// Check the assert repeated relay routes regression control.
fn assert_repeated_relay_routes() {
    // Any nonempty sequence of routes to these same producers records each exactly once.
    for width in 1..=4 {
        for mask in 0..(1 << width) {
            let imports = (0..width)
                .map(|index| {
                    if mask & (1 << index) == 0 {
                        "import './top'"
                    } else {
                        "import './relay'"
                    }
                })
                .collect::<Vec<_>>()
                .join("\n");
            let corpus = relay_route(&imports, &[]);
            let lines = corpus
                .sites
                .iter()
                .filter(|site| site.kind == "module-load")
                .map(|site| site.line)
                .collect::<Vec<_>>();
            assert_eq!(lines, [2, 2], "{imports}");
            assert_conditional_namespace_corpus("conditional.test.ts", corpus, 2);
        }
    }
}
