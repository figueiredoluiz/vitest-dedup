//! Final corpus and finding outcomes on the same permanent source used by the runtime oracle.
use super::*;
use crate::model::Rule;
use std::path::PathBuf;

mod budgets;
mod caller_hooks;
mod caller_lifecycle;
mod complete_lifecycle;
mod controls;
mod derived;
mod eval;
mod factories;
mod fixture_builders;
mod hooks;
mod nested;
mod refusals;

/// The shared operand proof preserves both comparable tests and their duplicate control.
#[test]
fn operand_completion_retains_owned_findings() {
    let mut results = corpora(
        &[
            (
                "value.ts",
                include_str!("../../../fixtures/oracle/operand-completion/value.ts"),
            ),
            (
                "proof.ts",
                include_str!("../../../fixtures/oracle/operand-completion/proof.ts"),
            ),
            (
                "case.test.ts",
                include_str!("../../../fixtures/oracle/operand-completion/case.test.ts"),
            ),
        ],
        &["case.test.ts"],
    );
    assert_eq!(results.len(), 1);
    let corpus = results.pop().unwrap();
    assert_eq!(corpus.tests.len(), 2);
    assert!(corpus.tests.iter().all(|case| case.exclusion.is_none()));
    assert_eq!(
        owned_findings("case.test.ts", corpus)
            .findings
            .iter()
            .filter(|finding| finding.rule == Rule::DuplicateTest)
            .count(),
        1,
    );
}

/// Findings retain source locations while grouping executions by their caller file.
fn findings(corpus: FileCorpus) -> Vec<crate::model::Finding> {
    findings_in(corpus, "slugs.test.ts")
}

/// Judge a corpus under its actual registration file.
fn findings_in(corpus: FileCorpus, path: &str) -> Vec<crate::model::Finding> {
    let config = crate::config::Config {
        root: PathBuf::from("."),
        include: Vec::new(),
        include_is_explicit: false,
        exclude: Vec::new(),
        rules: Default::default(),
        threshold: 0,
        vitest_major: None,
        source: "test".to_owned(),
    };
    crate::rules::run(&[(PathBuf::from(path), corpus.tests)], &config).findings
}

/// Counts duplicate tests through the owned project outcome, including helper provenance.
fn duplicate_count(path: &str, corpus: FileCorpus) -> usize {
    owned_findings(path, corpus)
        .findings
        .iter()
        .filter(|finding| finding.rule == Rule::DuplicateTest)
        .count()
}
