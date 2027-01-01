//! Shared private corpus-test support.
use super::*;

/// Select and prepare an isolation fixture under the platform's temporary parents.
pub(super) fn config_scope_fixture_with(
    prepare: impl Fn(&Path) -> std::io::Result<()>,
) -> tempfile::TempDir {
    #[cfg(unix)]
    let fallback = Some(std::path::PathBuf::from("/tmp"));
    #[cfg(windows)]
    let fallback = std::env::var_os("LOCALAPPDATA")
        .map(|directory| std::path::PathBuf::from(directory).join("Temp"));
    #[cfg(not(any(unix, windows)))]
    let fallback = None;
    // Discover the preferred parent through an atomically created private scratch directory.
    // The returned fixture is its sibling, so dropping the probe cannot remove the fixture.
    let result = match tempfile::tempdir() {
        Ok(probe) => {
            config_scope_fixture_under(probe.path().parent().unwrap(), fallback.as_deref(), prepare)
        }
        Err(error) => fallback.as_deref().map_or(Err(error), |parent| {
            config_scope_fixture_under(parent, None, prepare)
        }),
    };
    result.expect("a writable temporary directory for the config scope fixture")
}

/// Use the first writable scratch parent and give the fixture its own transform settings.
pub(super) fn config_scope_fixture_under(
    preferred: &Path,
    fallback: Option<&Path>,
    prepare: impl Fn(&Path) -> std::io::Result<()>,
) -> std::io::Result<tempfile::TempDir> {
    let create = |parent: &Path| {
        let parent = parent.canonicalize()?;
        let sources = crate::lang::Sources::default();
        let has_ambient_inputs = parent.ancestors().any(|directory| {
            ["package.json", "node_modules/vite", "node_modules/vitest"]
                .into_iter()
                .any(|entry| !sources.entry_absent(&directory.join(entry)))
        });
        let test_path = parent.join("fixture.test.ts");
        // Refuse any governing Vite or Vitest configuration without reading it.
        if has_ambient_inputs
            || !crate::framework::vitest::config::default_module_collection(
                &test_path,
                &parent,
                "",
                &sources,
                |_, _| None,
            )
            || !sources.transform_config_known(&test_path)
        {
            return Err(std::io::Error::other(
                "ambient configuration above scope fixture",
            ));
        }
        let directory = tempfile::tempdir_in(parent)?;
        fs::write(directory.path().join("tsconfig.json"), "{}")?;
        prepare(directory.path())?;
        Ok(directory)
    };
    create(preferred).or_else(|error| fallback.map_or(Err(error), create))
}

/// Check configuration behavior with the package hierarchy established by the fixture.
pub(super) fn assert_configured_conditional_namespace_route(files: &[(&str, &str)], loads: usize) {
    let directory = config_scope_fixture();
    let [corpus] = runs_at(directory.path(), "", files, &[&["conditional.test.ts"]])
        .remove(0)
        .try_into()
        .unwrap();
    assert_conditional_namespace_corpus("conditional.test.ts", corpus, loads);
}

/// The exact load count and the independent pair hold for each test file's corpus.
pub(super) fn assert_conditional_namespace_corpus(path: &str, corpus: FileCorpus, loads: usize) {
    assert_eq!(corpus.tests.len(), 2 + loads, "{path}");
    assert_eq!(
        corpus
            .exclusions()
            .get(&Exclusion::RegisteredElsewhere)
            .copied()
            .unwrap_or_default(),
        loads
    );
    let outcome = owned_findings(path, corpus);
    assert_eq!(outcome.findings.len(), 1);
    assert_eq!(outcome.findings[0].rule, crate::model::Rule::DuplicateTest);
}

/// Transport uncertainty without changing independent comparison eligibility or load order.
pub(super) fn assert_owned_registration_values(files: &[(&str, &str)], wrappers: usize) {
    let orders: &[&[&str]] = &[
        &["case.test.ts", "control.test.ts"],
        &["control.test.ts", "case.test.ts", "case.test.ts"],
    ];
    let results = runs(files, orders);
    for (order, batch) in orders.iter().zip(&results) {
        assert_eq!(batch.len(), order.len());
        for (path, corpus) in order.iter().zip(batch) {
            assert_eq!(corpus.parse_errors, 0);
            if *path == "control.test.ts" {
                assert_eq!(corpus.tests.len(), 2);
                assert!(corpus.tests.iter().all(|case| case.exclusion.is_none()));
            } else {
                assert_unproved_registration_corpus(corpus, wrappers);
            }
        }
    }
    let outcome = owned_outcome(vec![
        ("case.test.ts", results[0][0].clone()),
        ("control.test.ts", results[0][1].clone()),
    ]);
    assert_eq!(outcome.findings.len(), 1, "{:?}", outcome.findings);
    assert_eq!(outcome.findings[0].rule, crate::model::Rule::DuplicateTest);
}

/// Require the requested rule to stay silent while retaining diagnostics on failure.
pub(super) fn assert_rule_absent(outcome: crate::rules::Outcome, rule: crate::model::Rule) {
    assert!(
        outcome.findings.iter().all(|finding| finding.rule != rule),
        "{:?}",
        outcome.findings
    );
}

/// Read one caller together with its imported factory.
pub(super) fn factory_corpus(factory: &str, caller: &str) -> FileCorpus {
    corpora(
        &[("case.test.ts", caller), ("factory.ts", factory)],
        &["case.test.ts"],
    )
    .remove(0)
}

/// Assert the writer/read batch refuses its reader while an isolated reader stays eligible.
pub(super) fn assert_mutation_reader(results: &[FileCorpus]) {
    assert_eq!(results[0].tests.len(), 2);
    assert_eq!(results[1].tests.len(), 1);
    assert_eq!(
        results[0].tests[1].exclusion,
        Some(Exclusion::OrderDependentState)
    );
    assert_eq!(results[1].tests[0].exclusion, None);
    assert_rule_absent(
        owned_outcome(vec![
            ("a.test.ts", results[0].clone()),
            ("b.test.ts", results[1].clone()),
        ]),
        crate::model::Rule::CrossFileDuplicate,
    );
}

/// Retain the explicit wrapper-refusal expectation across independently read callers.
pub(super) fn assert_all_wrappers_refused(results: &[FileCorpus]) {
    assert!(
        results
            .iter()
            .flat_map(|corpus| &corpus.tests)
            .all(|case| case.exclusion == Some(Exclusion::RegisteredElsewhere)),
        "{results:?}"
    );
}

/// Read selected files under one shared project authority.
pub(super) fn corpora(files: &[(&str, &str)], tests: &[&str]) -> Vec<FileCorpus> {
    runs(files, &[tests]).remove(0)
}

/// The corpus of the test files each of `orders` names, read in that order in a run of its own,
/// all over one project holding `files`.
pub(super) fn runs(files: &[(&str, &str)], orders: &[&[&str]]) -> Vec<Vec<FileCorpus>> {
    runs_under("", files, orders)
}

/// Read the same corpus with discovery limited to one directory within the project.
pub(super) fn runs_under(
    root: &str,
    files: &[(&str, &str)],
    orders: &[&[&str]],
) -> Vec<Vec<FileCorpus>> {
    let dir = tempfile::tempdir().unwrap();
    runs_at(dir.path(), root, files, orders)
}

/// Populate the owned fixture and read its requested test orders from the selected root.
pub(super) fn runs_at(
    directory: &Path,
    root: &str,
    files: &[(&str, &str)],
    orders: &[&[&str]],
) -> Vec<Vec<FileCorpus>> {
    for (path, content) in files {
        let path = directory.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }
    let root = directory.join(root);
    let setting = Setting::vitest5(&root);
    orders
        .iter()
        .map(|order| {
            let mut run = Run::default();
            order
                .iter()
                .map(|test| {
                    let path = root.join(test);
                    let source = fs::read_to_string(&path).unwrap();
                    file(&path, &source, setting, &mut run).unwrap()
                })
                .collect()
        })
        .collect()
}

/// The tests of one file, by title (a row's title gains `#row`).
pub(super) fn by_title(source: &str) -> HashMap<String, TestCase> {
    let corpus = corpora(&[("a.test.ts", source)], &["a.test.ts"]).remove(0);
    corpus
        .tests
        .into_iter()
        .map(|test| {
            let title = match test.row {
                Some(row) => format!("{}#{row}", test.title.clone().unwrap_or_default()),
                None => test.title.clone().unwrap_or_default(),
            };
            (title, test)
        })
        .collect()
}

pub(super) const HEADER: &str =
    "import { test, describe, beforeEach, aroundEach, expect, vi } from 'vitest'\n";
