//! Shared private corpus-test support.
use super::*;

/// Read one fixture with the test's remaining table allowances.
pub(super) fn read_table_fixture(path: &Path, source: &str, run: &mut Run) -> FileCorpus {
    let root = path.parent().unwrap();
    let parsed = crate::lang::parse_project(path, source, &run.sources, root).unwrap();
    super::super::read_parsed(
        crate::corpus::runners::Module {
            path,
            source,
            parsed: &parsed,
        },
        Setting::vitest5(root),
        run,
        None,
    )
    .unwrap()
}

/// Record an already-read fixture so assertions observe the same counts as the CLI.
pub(super) fn record_table_fixture(path: &Path, corpus: FileCorpus) -> (Engine, bool) {
    let mut engine = Engine::default();
    let (_, partial) = engine.record(RecordRead {
        relative: path,
        read: Ok(Ok(corpus)),
        keep_sites: false,
        further: Vec::new(),
        confined: false,
        limit: None,
    });
    (engine, partial)
}

/// Read the recorded completeness classes without changing the engine's result.
pub(super) fn table_causes(engine: &Engine) -> crate::model::IncompleteCauses {
    let mut causes = crate::model::IncompleteCauses::default();
    engine.record_read_causes(&mut causes);
    causes
}

/// The table allowance must preserve the separate duplicate-name finding in these fixtures.
pub(super) fn assert_independent_names(path: &str, corpus: FileCorpus) {
    let findings = owned_findings(path, corpus).findings;
    assert!(findings
        .iter()
        .any(|f| f.rule == crate::model::Rule::DuplicateTestName
            && f.titles == ["independent", "independent"]));
}

/// Analyze one input with a deliberately small binding allowance.
pub(super) fn with_binding_allowance(path: &Path, source: &str, limit: usize) -> FileCorpus {
    let parsed = crate::lang::parse(path, source).unwrap();
    let mut run = Run {
        binding_work: crate::behavior::BindingWork::with_limit(limit),
        ..Run::default()
    };
    super::super::read_parsed(
        crate::corpus::runners::Module {
            path,
            source,
            parsed: &parsed,
        },
        Setting::vitest5(path.parent().unwrap()),
        &mut run,
        None,
    )
    .unwrap()
}

/// Select the trace rule whose contribution to the strict gate is under test.
pub(super) fn with_trace_rule(enabled: Option<crate::model::Rule>) -> crate::config::Config {
    use crate::model::{Rule, Severity};
    let mut config = subsumption_config();
    for rule in [
        Rule::NearDuplicateTest,
        Rule::SubsumedTest,
        Rule::ParameterizationCandidate,
    ] {
        config.rules.insert(
            rule,
            if Some(rule) == enabled {
                Severity::Warning
            } else {
                Severity::Off
            },
        );
    }
    config
}

/// An uncertain imported registration excludes its calls and their direct neighbors.
pub(super) fn assert_unproved_registration_corpus(corpus: &FileCorpus, wrappers: usize) {
    assert_eq!(corpus.tests.len(), wrappers + 2, "{corpus:?}");
    assert_eq!(
        corpus.exclusions().get(&Exclusion::RegisteredElsewhere),
        Some(&wrappers)
    );
    assert_eq!(
        corpus.exclusions().get(&Exclusion::UnprovedRunner),
        Some(&2)
    );
    let positions: Vec<_> = corpus
        .tests
        .iter()
        .filter(|case| case.exclusion == Some(Exclusion::RegisteredElsewhere))
        .map(|case| case.span.start.line)
        .collect();
    assert_eq!(positions, (3..3 + wrappers as u32).collect::<Vec<_>>());
}

/// The source of the two-case conditional namespace test file, with `statements` between its
/// import of the API and its two tests.
pub(super) fn conditional_root(statements: &str) -> String {
    format!(
        "import {{ expect, test }} from 'vitest';\n{statements}\n\
         test('conditional namespace left', () => expect(11).toBe(11));\n\
         test('conditional namespace right', () => expect(11).toBe(11));"
    )
}

/// The corpus of the two-case conditional namespace test file `root`, read over `files`.
pub(super) fn conditional_route(root: String, files: Vec<(&str, String)>) -> FileCorpus {
    let mut sources = vec![("conditional.test.ts", root)];
    sources.extend(files);
    let sources = sources
        .iter()
        .map(|(path, source)| (*path, source.as_str()));
    let [corpus] = corpora(&sources.collect::<Vec<_>>(), &["conditional.test.ts"])
        .try_into()
        .unwrap();
    corpus
}

/// Exercise the stock wrapper on the owned conditional namespace fixture.
pub(super) fn assert_wrapped_conditional_namespace_route(config: &str, loads: usize) {
    assert_configured_conditional_namespace_route(
        &[
            (
                "conditional.test.ts",
                include_str!(
                    "../../../fixtures/oracle/conditional-namespace-load/conditional.test.ts"
                ),
            ),
            (
                "barrel.ts",
                include_str!("../../../fixtures/oracle/conditional-namespace-load/barrel.ts"),
            ),
            (
                "helper.ts",
                include_str!("../../../fixtures/oracle/conditional-namespace-load/helper.ts"),
            ),
            ("vitest.config.ts", config),
        ],
        loads,
    );
}

/// Write the member's test inputs and create the installed wrapper link on the same filesystem.
pub(super) fn prepare_linked_wrapper(
    root: &Path,
    package_dir: &str,
    link_manifest: bool,
    manifest: &[u8],
) -> std::io::Result<()> {
    let member = root.join("packages/app");
    fs::create_dir_all(&member)?;
    for (path, content) in [
        (
            "conditional.test.ts",
            include_str!("../../../fixtures/oracle/conditional-namespace-load/conditional.test.ts"),
        ),
        (
            "helper.ts",
            include_str!("../../../fixtures/oracle/conditional-namespace-load/helper.ts"),
        ),
        (
            "barrel.ts",
            include_str!("../../../fixtures/oracle/conditional-namespace-load/barrel.ts"),
        ),
        (
            "vitest.config.ts",
            include_str!(
                "../../../tests/fixtures/conditional-namespace-load/linked-wrapper-config.ts"
            ),
        ),
        (
            "package.json",
            r#"{"name":"owned-member","type":"module","devDependencies":{"vite":"8.3.4"}}"#,
        ),
    ] {
        fs::write(member.join(path), content)?;
    }
    let package = root.join(package_dir);
    fs::create_dir_all(&package)?;
    fs::write(package.join("package.json"), manifest)?;
    link_installed_wrapper(&member, package, link_manifest)
}

/// Both direct tests survive a helper whose evaluation is unproved.
pub(super) fn assert_conditional_namespace_helper_unproved(helper: &str) {
    assert_owned_conditional_namespace_route(
        &[
            (
                "conditional.test.ts",
                include_str!(
                    "../../../fixtures/oracle/conditional-namespace-load/conditional.test.ts"
                ),
            ),
            (
                "barrel.ts",
                include_str!("../../../fixtures/oracle/conditional-namespace-load/barrel.ts"),
            ),
            ("helper.ts", helper),
        ],
        0,
    );
}

/// Each route must extract both direct tests and preserve their duplicate finding.
pub(super) fn assert_owned_conditional_namespace_route(files: &[(&str, &str)], loads: usize) {
    let [corpus] = corpora(files, &["conditional.test.ts"]).try_into().unwrap();
    assert_conditional_namespace_corpus("conditional.test.ts", corpus, loads);
}

/// Scope fixtures need a scratch parent free from ambient package configuration.
pub(super) fn config_scope_fixture() -> tempfile::TempDir {
    config_scope_fixture_with(|_| Ok(()))
}
