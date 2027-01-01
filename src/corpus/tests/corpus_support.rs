//! Shared private corpus-test support.
use super::*;

/// Counts extracted and excluded cases from an owned source before any finding assertion.
pub(super) fn counted_corpus(
    source: &str,
    path: &str,
    tests: usize,
    excluded: usize,
) -> FileCorpus {
    let corpus = corpora(&[(path, source)], &[path]).remove(0);
    assert_eq!(corpus.tests.len(), tests);
    assert_eq!(
        corpus
            .tests
            .iter()
            .filter(|case| case.exclusion.is_some())
            .count(),
        excluded
    );
    corpus
}

/// Runs an owned oracle source through the corpus and asserts counts before name findings.
pub(super) fn assert_owned_names(
    source: &str,
    path: &str,
    counts: CasePopulation,
    expected: &[&str],
) {
    let (tests, excluded) = counts;
    let corpus = counted_corpus(source, path, tests, excluded);
    let outcome = owned_findings(path, corpus);
    let names: Vec<_> = outcome
        .findings
        .iter()
        .filter(|finding| finding.rule == crate::model::Rule::DuplicateTestName)
        .collect();
    assert_eq!(names.len(), expected.len(), "{names:#?}");
    for (finding, title) in names.iter().zip(expected) {
        assert_eq!(finding.titles, [*title, *title]);
        assert_eq!(finding.locations.len(), 2);
    }
}

/// Expected extracted and excluded case counts for an owned source.
pub(super) type CasePopulation = (usize, usize);

/// Asserts which titled tests share a same-file key.
pub(super) fn keys(source: &str, equal: &[(&str, &str)], differ: &[(&str, &str)]) {
    let tests = by_title(&format!("{HEADER}{source}"));
    let test = |title: &str| {
        tests
            .get(title)
            .unwrap_or_else(|| panic!("no test {title}"))
    };
    for (left, right) in equal {
        assert_eq!(test(left).exclusion, None, "{left} is compared");
        assert_eq!(
            test(left).key,
            test(right).key,
            "{left} and {right} should be equal"
        );
    }
    for (left, right) in differ {
        assert_eq!(test(left).exclusion, None, "{left} is compared");
        assert_eq!(test(right).exclusion, None, "{right} is compared");
        assert_ne!(
            test(left).key,
            test(right).key,
            "{left} and {right} should differ"
        );
    }
}

/// Checks that every collected case retains its row identity before comparing row findings.
pub(super) fn owned_row_corpus(source: &str, tests: usize, excluded: usize) -> FileCorpus {
    let corpus = counted_corpus(source, "cases.test.ts", tests, excluded);
    assert!(corpus.tests.iter().all(|case| case.row.is_some()));
    corpus
}

/// The comparison names of a file's cases, sorted, with unnamed cases left out.
pub(super) fn sorted_names(corpus: &FileCorpus) -> Vec<String> {
    let mut names: Vec<_> = corpus
        .tests
        .iter()
        .filter_map(|case| case.name.as_ref().map(|name| name.join(" > ")))
        .collect();
    names.sort();
    names
}

/// Pins the exact duplicate-row groups and their common source locations.
pub(super) fn assert_owned_row_findings(corpus: FileCorpus, expected: &[(&str, usize)]) {
    let outcome = owned_findings("cases.test.ts", corpus);
    let rows: Vec<_> = outcome
        .findings
        .iter()
        .filter(|finding| finding.rule == crate::model::Rule::DuplicateEachRow)
        .collect();
    assert_eq!(rows.len(), expected.len(), "{rows:#?}");
    for (finding, &(title, count)) in rows.iter().zip(expected) {
        assert_eq!(finding.locations.len(), count);
        assert_eq!(finding.titles, vec![title; count]);
        assert!(finding
            .locations
            .iter()
            .all(|location| location == &finding.locations[0]));
    }
}

/// Run rules over already-counted owned cases with the built-in severities.
pub(super) fn owned_findings(path: &str, corpus: FileCorpus) -> crate::rules::Outcome {
    owned_outcome(vec![(path, corpus)])
}

/// Run rules over the already-counted owned cases of several files, as one run reports them.
pub(super) fn owned_outcome(corpora: Vec<(&str, FileCorpus)>) -> crate::rules::Outcome {
    let config = crate::config::Config {
        root: ".".into(),
        include: Vec::new(),
        include_is_explicit: false,
        exclude: Vec::new(),
        rules: Default::default(),
        threshold: 100,
        vitest_major: None,
        source: "test".to_owned(),
    };
    let (mut tests, mut suites, mut hooks) = (Vec::new(), Vec::new(), Vec::new());
    for (path, corpus) in corpora {
        let path = std::path::PathBuf::from(path);
        tests.push((path.clone(), corpus.tests));
        suites.push((path.clone(), corpus.suites));
        hooks.push((path, corpus.hooks));
    }
    crate::rules::run_with_hooks(&tests, &suites, &hooks, &config, &[])
}

/// Checks final subsumption claims only after the owned source's extraction is accounted for.
pub(super) fn subsumption_claim_count(source: &str, count: usize) -> usize {
    let corpus = corpora(&[("a.test.ts", source)], &["a.test.ts"]).remove(0);
    assert_eq!(corpus.tests.len(), count);
    assert!(corpus.tests.iter().all(|case| case.exclusion.is_none()));
    let config = subsumption_config();
    crate::rules::run(&[("a.test.ts".into(), corpus.tests)], &config)
        .findings
        .iter()
        .filter(|f| f.rule == crate::model::Rule::SubsumedTest)
        .count()
}

/// Enables the opt-in rule consistently for owned-source outcome checks.
pub(super) fn subsumption_config() -> crate::config::Config {
    crate::config::Config {
        rules: [(
            crate::model::Rule::SubsumedTest,
            crate::model::Severity::Warning,
        )]
        .into(),
        root: ".".into(),
        include: Vec::new(),
        include_is_explicit: false,
        exclude: Vec::new(),
        threshold: 100,
        vitest_major: None,
        source: "test".into(),
    }
}

/// The current dialect on Vitest 5, without globals or benchmarks, for the record tests.
pub(super) fn record_setting(root: &Path) -> Setting<'_> {
    Setting {
        dialect: crate::framework::current().dialect(),
        globals: false,
        root,
        benchmarks: false,
        formatting: crate::framework::Formatting::Vitest5,
        compare_suite_rows: true,
    }
}

/// Create the installed wrapper link after the owned package files exist.
pub(super) fn link_installed_wrapper(
    member: &Path,
    package: std::path::PathBuf,
    link_manifest: bool,
) -> std::io::Result<()> {
    let modules = member.join("node_modules");
    fs::create_dir_all(&modules)?;
    let installed = modules.join("vite");
    let (target, link) = if link_manifest {
        fs::create_dir(&installed)?;
        (package.join("package.json"), installed.join("package.json"))
    } else {
        (package, installed)
    };
    if !crate::confine::try_symlink(&target, &link) {
        return Err(std::io::Error::other(
            "cannot create the installed wrapper symlink",
        ));
    }
    Ok(())
}
