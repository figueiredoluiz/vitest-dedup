use super::{file, subsumption_config, with_trace_rule};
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

/// A file's table rows share binding work and retain flat comparison when the trace runs out.
#[test]
fn rows_share_binding_work_without_losing_flat_comparisons() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("rows.test.ts");
    let source = r"
        import { beforeEach, test, expect } from 'vitest';
        beforeEach(() => { const [left, right] = values; expect(left).toBe(right); });
        test.each([1, 2, 3])('row %i', (n) => {
            const [left, right] = [n, 2];
            expect(left + right).toBe(n);
        });
        test('plain', () => { expect(1).toBe(1); });
    ";
    let parsed = crate::lang::parse(&path, source).unwrap();
    let setting = Setting::vitest5(directory.path());
    let mut run = Run {
        diagnostics: true,
        binding_work: crate::behavior::BindingWork::with_limit(3),
        diagnostic_binding_work: crate::behavior::BindingWork::with_limit(3),
        ..Run::default()
    };
    crate::behavior::DATAFLOW_RUNS.with(|count| count.set(0));
    crate::behavior::INITIALIZER_SCANS.with(|count| count.set(0));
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
    assert_shared_binding_work(&corpus, &run);

    let fresh = file(&path, source, setting, &mut run).unwrap();
    assert_eq!(fresh.tests.len(), 4);
    assert!(fresh.tests.iter().all(|case| case.trace_complete));
}

/// Shared row and hook accounting preserves ordered traces before a fresh read resets work.
fn assert_shared_binding_work(corpus: &FileCorpus, run: &Run) {
    let cases = &corpus.tests;
    assert_eq!(cases.len(), 4);
    assert_eq!(
        crate::behavior::INITIALIZER_SCANS.with(|count| count.get()),
        1,
        "Only the row whose binding fits needs its initializer classified"
    );
    assert!(cases.iter().all(|case| case.exclusion.is_none()));
    assert_eq!(corpus.diagnostic_hooks.len(), 1);
    let (_, hook) = &corpus.diagnostic_hooks[0];
    assert!(hook.views.as_ref().unwrap().trace.is_some());
    assert_eq!(
        run.diagnostic_binding_work,
        crate::behavior::BindingWork::with_limit(0)
    );
    assert_eq!(
        crate::behavior::DATAFLOW_RUNS.with(|count| count.get()),
        3,
        "Only the first row, the plain test and the diagnostic hook need dataflow"
    );
    let traces: Vec<_> = cases
        .iter()
        .map(|case| (case.title.as_deref(), case.trace_complete))
        .collect();
    assert_eq!(
        traces,
        [
            (Some("row %i"), true),
            (Some("row %i"), false),
            (Some("row %i"), false),
            (Some("plain"), true)
        ]
    );
}
