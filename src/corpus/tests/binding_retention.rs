use super::{subsumption_config, with_trace_rule};
use crate::corpus::{
    read_parsed, runners::Module, Engine, Exclusion, FileCorpus, RecordRead, Run, Setting,
};
use crate::model::{ExclusionReason, Rule};
use std::path::Path;

/// The owned mixed-rule case keeps exact findings when only trace comparisons lose their budget.
#[test]
fn binding_work_keeps_owned_exact_findings_at_exhaustion() {
    let source = concat!(
        "test.each`value\n${1}`('unbound input', () => { const [a, b] = [1, 1]; expect(this).toBe(this); });\n",
        include_str!("../../../fixtures/recall/mixed-duplicate-test-and-subsumed/cart.test.ts")
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cart.test.ts");
    let parsed = crate::lang::parse(&path, source).unwrap();
    let setting = Setting::vitest5(dir.path());
    for (limit, subsets) in [(8, 1), (0, 0)] {
        let mut run = Run::default();
        // Start the fixture at the tail of a file's production allowance.
        run.binding_work.spend(256 * 1024 - limit).unwrap();
        let corpus = read_parsed(
            Module {
                path: &path,
                source,
                parsed: &parsed,
            },
            setting,
            &mut run,
            None,
        )
        .unwrap();
        assert_binding_cases(&corpus, limit);
        let mut engine = record_binding_cases(&path, corpus, limit);
        let files = engine.take_files();
        assert_trace_limits(&files, limit);
        assert_binding_findings(&files, limit, subsets);
    }
}

/// Case counts distinguish retained exact comparisons from exhausted traces.
fn assert_binding_cases(corpus: &FileCorpus, limit: usize) {
    assert_eq!(corpus.tests.len(), 5);
    assert_eq!(
        corpus.exclusions().get(&Exclusion::UnprovedTableRow),
        Some(&1)
    );
    assert_eq!(
        corpus
            .tests
            .iter()
            .filter(|test| test.exclusion.is_none() && test.trace_complete)
            .count(),
        if limit == 0 { 0 } else { 4 }
    );
}

/// Recording retains the independent table refusal and records exhausted trace work.
fn record_binding_cases(path: &Path, corpus: FileCorpus, limit: usize) -> Engine {
    let mut engine = Engine::default();
    let (excluded, _) = engine.record(RecordRead {
        relative: path,
        read: Ok(Ok(corpus)),
        keep_sites: false,
        further: vec![],
        confined: false,
        limit: None,
    });
    assert_eq!(
        excluded
            .unwrap()
            .other_reasons
            .contains(&ExclusionReason::IncompleteTrace),
        limit == 0
    );
    engine
}

/// Every trace-rule selection preserves the exact finding and its own limit causes.
fn assert_trace_limits(files: &crate::rules::Files, limit: usize) {
    for enabled in [
        None,
        Some(Rule::NearDuplicateTest),
        Some(Rule::SubsumedTest),
        Some(Rule::ParameterizationCandidate),
    ] {
        let report = crate::rules::run(files, &with_trace_rule(enabled));
        let mut causes = crate::model::IncompleteCauses::default();
        report.record_limits(&mut causes);
        assert_eq!(
            causes.hit_limits(),
            limit == 0 && enabled.is_some(),
            "{enabled:?}, allowance {limit}"
        );
        assert_eq!(causes.any(), causes.hit_limits());
        assert!(!causes.failed_reads());
        assert_eq!(
            report
                .findings
                .iter()
                .filter(|item| item.rule == Rule::DuplicateTest)
                .count(),
            1
        );
    }
}

/// Combined findings retain their exact participants and budget-dependent subsumption count.
fn assert_binding_findings(files: &crate::rules::Files, limit: usize, subsets: usize) {
    let outcome = crate::rules::run(files, &subsumption_config());
    let matches = |rule| {
        outcome
            .findings
            .iter()
            .filter(move |finding| finding.rule == rule)
    };
    assert_eq!(matches(Rule::DuplicateTest).count(), 1, "budget {limit}");
    let exact = matches(Rule::DuplicateTest).next().unwrap();
    assert_eq!(
        exact.titles,
        ["settles the balance", "settles the balance again"]
    );
    assert_eq!(
        matches(Rule::SubsumedTest).count(),
        subsets,
        "budget {limit}"
    );
}
