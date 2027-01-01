//! Regression controls for table cutoffs.
use super::*;

/// An unreadable suite keeps its read refusal even beside an independently capped ancestor.
#[test]
pub(super) fn unread_suite_placeholders_do_not_spend_expansion_work() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("unread-suites.test.ts");
    let source = include_str!("../../../../tests/fixtures/table-allowance/unread-suites.test.ts");
    fs::write(&path, source).unwrap();
    for (frames, cases) in [(16, 16), (16, 0), (0, 16), (0, 0)] {
        let mut run = Run::default();
        run.tables.suite_rows_used =
            super::super::super::table_frames::MAX_FILE_SUITE_FRAMES - frames;
        run.tables.cases_used = super::super::super::MAX_TABLE_CASES_PER_FILE - cases;
        let corpus = read_table_fixture(&path, source, &mut run);
        assert_eq!(corpus.tests.len(), if frames == 0 { 4 } else { 5 });
        let mut unread = 0;
        for case in &corpus.tests {
            let title = case.title.as_deref();
            if matches!(title, Some("plain child" | "nested child")) {
                unread += 1;
                assert_eq!(case.exclusion, Some(Exclusion::UnprovedSuiteRow));
                assert_eq!(
                    case.table_instances.is_some(),
                    frames == 0 && title == Some("nested child")
                );
            }
        }
        assert_eq!(unread, corpus.tests.len() - 2);
        assert_eq!(
            run.tables.cases_used,
            super::super::super::MAX_TABLE_CASES_PER_FILE - cases
        );
        assert_independent_names("unread-suites.test.ts", corpus.clone());
        let (engine, _) = record_table_fixture(&path, corpus);
        assert!(table_causes(&engine).failed_reads());
        assert_eq!(table_causes(&engine).hit_limits(), frames == 0);
    }
}

/// Independent suite and title refusals survive a smaller file allowance.
#[test]
pub(super) fn suite_cutoffs_preserve_independent_read_failures() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("suite-cutoff.test.ts");
    let source = include_str!("../../../../tests/fixtures/table-allowance/suite-cutoff.test.ts");
    fs::write(&path, source).unwrap();
    for (declaration, remaining, count, unread, limited) in [
        (4, 20, 11, 3, false),
        (4, 0, 5, 3, true),
        (2, 20, 5, 3, false),
        (2, 2, 5, 3, true),
        (2, 0, 5, 3, true),
    ] {
        let mut run = Run::default();
        run.tables.frames_per_declaration = declaration;
        run.tables.suite_rows_used =
            super::super::super::table_frames::MAX_FILE_SUITE_FRAMES - remaining;
        let corpus = read_table_fixture(&path, source, &mut run);
        assert_eq!(corpus.tests.len(), count, "{declaration}/{remaining}");
        assert_eq!(
            corpus
                .tests
                .iter()
                .filter(|case| case.table_instances.is_some())
                .count(),
            if limited { 3 } else { 0 },
            "{declaration}/{remaining}"
        );
        assert_independent_names("suite-cutoff.test.ts", corpus.clone());
        let (engine, _) = record_table_fixture(&path, corpus);
        let causes = table_causes(&engine);
        assert_eq!(
            causes.unresolved_contexts, unread,
            "{declaration}/{remaining}"
        );
        assert_eq!(causes.hit_limits(), limited, "{declaration}/{remaining}");
    }
}

/// A file-wide allowance admits whole table invocations and preserves ordinary name findings.
#[test]
pub(super) fn table_case_allowance_preserves_standalone_duplicates() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("rows.test.ts");
    let source = include_str!("../../../../fixtures/oracle/table-row-allowance/rows.test.ts");
    fs::write(&path, source).unwrap();
    let setting = Setting::vitest5(root.path());
    let mut run = Run::default();
    let parsed = crate::lang::parse_project(&path, source, &run.sources, root.path()).unwrap();
    let module = crate::corpus::runners::Module {
        path: &path,
        source,
        parsed: &parsed,
    };
    for (remaining, total, refused) in [(0, 4, 2), (1, 4, 2), (2, 5, 1), (3, 5, 1), (4, 6, 0)] {
        run.tables.cases_used = super::super::super::MAX_TABLE_CASES_PER_FILE - remaining;
        let corpus = super::super::super::read_parsed(module, setting, &mut run, None).unwrap();
        assert_eq!(corpus.tests.len(), total);
        let markers: Vec<_> = corpus
            .tests
            .iter()
            .filter(|case| case.exclusion == Some(Exclusion::TableCaseLimit))
            .collect();
        assert_eq!(markers.len(), refused);
        assert!(markers
            .iter()
            .all(|case| case.name.is_none() && case.row.is_none()));
        assert_eq!(
            corpus
                .tests
                .iter()
                .filter(|case| case.exclusion.is_none())
                .count(),
            total - refused
        );
        let outcome = owned_findings("rows.test.ts", corpus);
        let names: Vec<_> = outcome
            .findings
            .iter()
            .filter(|finding| finding.rule == crate::model::Rule::DuplicateTestName)
            .collect();
        assert_eq!(names.len(), 1);
        assert_eq!(names[0].titles, ["stable", "stable"]);
    }
    run.tables.cases_used = super::super::super::MAX_TABLE_CASES_PER_FILE;
    let fresh = file(&path, source, setting, &mut run).unwrap();
    assert_eq!(fresh.tests.len(), 6);
    assert!(fresh.tests.iter().all(|case| case.exclusion.is_none()));
}

/// Rows with distinct inputs still belong to a single registration and cannot pair with each other.
#[test]
pub(super) fn binding_limit_on_rows_of_one_declaration_keeps_the_run_complete() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rows.test.ts");
    let source = "import {test,expect} from 'vitest'; test.each([1,2,3])('row %i', n => { const [a,b] = input; expect(a).toBe(n); expect(b).toBe(n); });";
    let corpus = with_binding_allowance(&path, source, 0);
    assert_eq!(corpus.tests.len(), 3);
    assert!(corpus
        .tests
        .iter()
        .all(|case| case.exclusion.is_none() && case.binding_limited));
    let mut engine = Engine::default();
    engine.record(RecordRead {
        relative: &path,
        read: Ok(Ok(corpus)),
        keep_sites: false,
        further: vec![],
        confined: false,
        limit: None,
    });
    let outcome = crate::rules::run(&engine.take_files(), &subsumption_config());
    let mut causes = crate::model::IncompleteCauses::default();
    outcome.record_limits(&mut causes);
    assert!(
        !causes.any(),
        "rows from one declaration cannot lose a comparison"
    );
}

/// An unsupported trace shape alone does not mark the run binding-limited.
#[test]
pub(super) fn unsupported_trace_shape_alone_leaves_the_run_complete() {
    use crate::model::Rule;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shape.test.ts");
    let source = "import { test, expect } from 'vitest'; test('branch', () => { const [x] = [1]; if (x) { expect(x).toBe(1); } }); test('plain', () => { expect(2).toBe(2); expect(3).toBe(3); });";
    let corpus = with_binding_allowance(&path, source, 100);
    assert_eq!(corpus.tests.len(), 2);
    assert!(!corpus.tests[0].trace_complete);
    assert!(corpus.tests.iter().all(|case| !case.binding_limited));
    let files = [(path, corpus.tests)];
    for rule in [
        Rule::NearDuplicateTest,
        Rule::SubsumedTest,
        Rule::ParameterizationCandidate,
    ] {
        let report = crate::rules::run(&files, &with_trace_rule(Some(rule)));
        assert!(!report.binding_scan_exhausted, "{rule:?}");
    }
}

/// A binding-limited multi-declaration file skips trace rules without affecting exact rules
/// or other files, preventing partial-table findings and budget-induced near matches.
#[test]
pub(super) fn binding_limit_skips_trace_rules_only_in_the_exhausted_file() {
    use crate::model::Rule;
    let dir = tempfile::tempdir().unwrap();
    let limited_path = dir.path().join("limited.test.ts");
    let clean_path = dir.path().join("clean.test.ts");
    // Three tests with the same parameterization shape and near-duplicate events: the first two
    // trace cleanly and the third exhausts the binding allowance.
    let limited_source = concat!(
        "import { test, expect } from 'vitest';",
        "test('one', () => { const [x] = [1]; expect(x).toBe(1); mark(); });",
        "test('two', () => { const [x] = [2]; expect(x).toBe(2); mark(); });",
        "test('three', () => { const [x] = [3]; expect(x).toBe(3); mark(); });",
    );
    let clean_source = concat!(
        "import { test, expect } from 'vitest';",
        "test('clean-a', () => { expect(1).toBe(1); mark(); });",
        "test('clean-b', () => { mark(); expect(1).toBe(1); });",
    );
    let limited_cases = with_binding_allowance(&limited_path, limited_source, 4).tests;
    assert_eq!(limited_cases.len(), 3);
    assert_eq!(
        limited_cases
            .iter()
            .filter(|case| case.binding_limited)
            .count(),
        1
    );
    let clean_cases = with_binding_allowance(&clean_path, clean_source, 100).tests;
    let files = [
        (limited_path.clone(), limited_cases),
        (clean_path, clean_cases),
    ];
    let config = subsumption_config();
    let report = crate::rules::run(&files, &config);
    assert!(report.binding_scan_exhausted);
    assert!(
        report
            .findings
            .iter()
            .all(|finding| finding.locations.iter().all(|loc| loc.path != limited_path)),
        "exhausted file must not emit partial parameterization or budget-induced near matches: {:?}",
        report.findings
    );
    assert!(
        report
            .findings
            .iter()
            .any(|finding| finding.rule == Rule::NearDuplicateTest),
        "independent clean file must still report its trace findings"
    );
}
