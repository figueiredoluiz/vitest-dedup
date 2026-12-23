use super::{file, Engine, Exclusion, Failure, FileCorpus, RecordRead, Run, Setting, TestCase};
use crate::framework::vitest::DIALECT;
use crate::model::{ExclusionReason, Position};
use std::collections::HashMap;
use std::fs;
use std::path::Path;

mod activation;
mod completion;
mod dynamic_import;
mod export_identity;
mod import_keys;
mod import_limits;
mod local_helpers;
mod module_meta;
mod nc64;
mod nc65;
mod normal_properties;
mod runners;
mod sequence_values;
mod table_allowance;

/// Read one fixture with the test's remaining table allowances.
fn read_table_fixture(path: &Path, source: &str, run: &mut Run) -> FileCorpus {
    let root = path.parent().unwrap();
    let parsed = crate::lang::parse_project(path, source, &run.sources, root).unwrap();
    super::read_parsed(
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
fn record_table_fixture(path: &Path, corpus: FileCorpus) -> (Engine, bool) {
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
fn table_causes(engine: &Engine) -> crate::model::IncompleteCauses {
    let mut causes = crate::model::IncompleteCauses::default();
    engine.record_read_causes(&mut causes);
    causes
}

/// The table allowance must preserve the separate duplicate-name finding in these fixtures.
fn assert_independent_names(path: &str, corpus: FileCorpus) {
    let findings = owned_findings(path, corpus).findings;
    assert!(findings
        .iter()
        .any(|f| f.rule == crate::model::Rule::DuplicateTestName
            && f.titles == ["independent", "independent"]));
}

/// Sibling declarations share the frame budget; refusing a suite-only proof is also visible.
#[test]
fn suite_frames_share_a_file_allowance() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("suites.test.ts");
    let source = include_str!("../../fixtures/oracle/table-row-allowance/suites.test.ts");
    fs::write(&path, source).unwrap();
    let mut run = Run::default();
    let parsed = crate::lang::parse_project(&path, source, &run.sources, root.path()).unwrap();
    let setting = Setting::vitest5(root.path());
    for (remaining, count, excluded, suite_refused) in
        [(2, 5, 1, false), (4, 6, 0, true), (6, 6, 0, false)]
    {
        run.tables.suite_rows_used = super::table_frames::MAX_FILE_SUITE_FRAMES - remaining;
        let corpus = super::read_parsed(
            crate::corpus::runners::Module {
                path: &path,
                source,
                parsed: &parsed,
            },
            setting,
            &mut run,
            None,
        )
        .unwrap();
        assert_eq!(corpus.tests.len(), count, "{remaining}");
        assert_eq!(
            corpus
                .exclusions()
                .get(&Exclusion::TableCaseLimit)
                .copied()
                .unwrap_or(0),
            excluded,
            "{remaining}"
        );
        assert_eq!(
            corpus.context_refusals.contains(&Exclusion::TableCaseLimit),
            suite_refused,
            "{remaining}"
        );
        assert_independent_names("suites.test.ts", corpus);
    }
}

/// Both test-row and suite-only cutoffs retain read uncertainty alongside their strict limit.
#[test]
fn table_cutoffs_select_limits_independently_of_read_errors() {
    let root = tempfile::tempdir().unwrap();
    for (name, source, suite_only) in [
        (
            "rows.test.ts",
            include_str!("../../fixtures/oracle/table-row-allowance/rows.test.ts"),
            false,
        ),
        (
            "suites.test.ts",
            include_str!("../../fixtures/oracle/table-row-allowance/suites.test.ts"),
            true,
        ),
    ] {
        let path = root.path().join(name);
        fs::write(&path, source).unwrap();
        let mut run = Run::default();
        if suite_only {
            run.tables.suite_rows_used = super::table_frames::MAX_FILE_SUITE_FRAMES - 4;
        } else {
            run.tables.cases_used = super::MAX_TABLE_CASES_PER_FILE - 2;
        }
        let corpus = read_table_fixture(&path, source, &mut run);
        assert_eq!(corpus.tests.len(), if suite_only { 6 } else { 5 });
        let (engine, partial) = record_table_fixture(name.as_ref(), corpus);
        assert!(!partial);
        assert_eq!(engine.unresolved, usize::from(!suite_only));
        assert_eq!(engine.eligible, if suite_only { 6 } else { 5 }, "{name}");
        let mut causes = table_causes(&engine);
        assert!(causes.any() && causes.hit_limits() && causes.failed_reads());
        causes.files_unreadable += 1;
        engine.record_read_causes(&mut causes);
        assert_eq!(causes.files_unreadable, 1);
        assert!(causes.hit_limits() && causes.failed_reads());
    }
}

/// Refusing a table keeps its known runtime population in the denominator without expanding it.
#[test]
fn omitted_table_cases_keep_their_known_gate_population() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("weights.test.ts");
    for (registration, eligible) in [
        ("test.each([1,,3])('row', n => expect(n).toBe(1))", 2),
        ("for (const x of [1,2,3]) { test.each([1,2])('row', n => expect(n).toBe(x)) }", 6),
        ("test.each([1,2])('placeholder')", 0),
        ("describe.each([1,2])('outer', () => { describe.each([1,2,3])('inner', () => { test.each([1,2])('row', n => expect(n).toBe(1)) }) })", 12),
    ] {
        let source = format!("import {{describe,test,expect}} from 'vitest'; {registration}; test('control', () => expect(1).toBe(1));");
        fs::write(&path, &source).unwrap();
        for frames_left in [0, 1, 4, 16] {
            let mut run = Run::default();
            run.tables.cases_used = super::MAX_TABLE_CASES_PER_FILE;
            run.tables.suite_rows_used = super::table_frames::MAX_FILE_SUITE_FRAMES - frames_left;
            let corpus = read_table_fixture(&path, &source, &mut run);
            assert_eq!(corpus.tests.len(), 2, "{registration}");
            let (engine, _) = record_table_fixture(&path, corpus);
            assert_eq!(engine.unresolved, 1);
            assert_eq!(engine.eligible, eligible + 1, "{registration}, {frames_left}");
        }
    }
}

/// Row limits preserve independent failures found while reading the same registration.
#[test]
fn capped_tables_keep_their_registration_read_failures() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("mixed.test.ts");
    let source = include_str!("../../tests/fixtures/table-allowance/mixed.test.ts");
    fs::write(&path, source).unwrap();
    for remaining in [6, 0] {
        let mut run = Run::default();
        run.tables.cases_used = super::MAX_TABLE_CASES_PER_FILE - remaining;
        let corpus = read_table_fixture(&path, source, &mut run);
        let excluded = if remaining == 0 { 3 } else { 6 };
        assert_eq!(corpus.tests.len(), excluded + 2);
        assert_independent_names("mixed.test.ts", corpus.clone());
        let (engine, _) = record_table_fixture(&path, corpus);
        let causes = table_causes(&engine);
        assert_eq!(engine.unresolved, excluded);
        assert_eq!(causes.unresolved_contexts, excluded);
        assert!(causes.failed_reads());
        assert_eq!(causes.hit_limits(), remaining == 0);
    }
}

/// Capped title inputs remain unverified without trying to classify skipped values.
#[test]
fn omitted_title_operands_preserve_independent_read_failures() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("title-operands.test.ts");
    let source = include_str!("../../tests/fixtures/table-allowance/title-operands.test.ts");
    fs::write(&path, source).unwrap();
    for remaining in [32, 0] {
        let mut run = Run::default();
        run.tables.suite_rows_used = super::table_frames::MAX_FILE_SUITE_FRAMES - remaining;
        let corpus = read_table_fixture(&path, source, &mut run);
        let invocations = if remaining == 0 { 1 } else { 2 };
        assert_eq!(corpus.tests.len(), 7 * invocations + 2);
        let unknown: Vec<_> = corpus
            .tests
            .iter()
            .filter(|case| case.exclusion == Some(Exclusion::UnresolvedTitle))
            .map(|case| case.span.start.line)
            .collect();
        let expected: Vec<_> = source
            .lines()
            .enumerate()
            .filter(|(_, line)| {
                remaining != 0
                    && line.trim_start().starts_with("test(")
                    && (line.contains("makeTitle()") || line.contains("typeof label"))
            })
            .flat_map(|(index, _)| std::iter::repeat_n(index as u32 + 1, invocations))
            .collect();
        assert_eq!(
            expected.len(),
            if remaining == 0 { 0 } else { 6 * invocations }
        );
        assert_eq!(unknown, expected, "frames remaining {remaining}");
        assert_independent_names("title-operands.test.ts", corpus.clone());
        let (engine, _) = record_table_fixture(&path, corpus);
        let causes = table_causes(&engine);
        assert!(causes.failed_reads());
        assert_eq!(causes.hit_limits(), remaining == 0);
    }
}

/// Proved callback refusals keep their read cause alongside a tagged table's case cutoff.
#[test]
fn tagged_callback_refusals_survive_the_case_limit() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("tagged-callback.test.ts");
    let source = include_str!("../../tests/fixtures/table-allowance/tagged-callback.test.ts");
    fs::write(&path, source).unwrap();
    for remaining in [5, 0] {
        let mut run = Run::default();
        run.tables.cases_used = super::MAX_TABLE_CASES_PER_FILE - remaining;
        let corpus = read_table_fixture(&path, source, &mut run);
        assert_eq!(corpus.tests.len(), 7);
        let unread: Vec<_> = corpus
            .tests
            .iter()
            .filter(|case| case.exclusion == Some(Exclusion::UnprovedTableRow))
            .map(|case| case.title.as_deref().unwrap())
            .collect();
        assert_eq!(unread, ["tagged receiver", "whole object"]);
        assert_independent_names("tagged-callback.test.ts", corpus.clone());
        let (engine, _) = record_table_fixture(&path, corpus);
        let causes = table_causes(&engine);
        assert_eq!(
            causes.unresolved_contexts,
            if remaining == 0 { 5 } else { 2 }
        );
        assert_eq!(causes.hit_limits(), remaining == 0);
    }
}

/// An unreadable suite keeps its read refusal even beside an independently capped ancestor.
#[test]
fn unread_suite_placeholders_do_not_spend_expansion_work() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("unread-suites.test.ts");
    let source = include_str!("../../tests/fixtures/table-allowance/unread-suites.test.ts");
    fs::write(&path, source).unwrap();
    for (frames, cases) in [(16, 16), (16, 0), (0, 16), (0, 0)] {
        let mut run = Run::default();
        run.tables.suite_rows_used = super::table_frames::MAX_FILE_SUITE_FRAMES - frames;
        run.tables.cases_used = super::MAX_TABLE_CASES_PER_FILE - cases;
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
            super::MAX_TABLE_CASES_PER_FILE - cases
        );
        assert_independent_names("unread-suites.test.ts", corpus.clone());
        let (engine, _) = record_table_fixture(&path, corpus);
        assert!(table_causes(&engine).failed_reads());
        assert_eq!(table_causes(&engine).hit_limits(), frames == 0);
    }
}

/// Independent suite and title refusals survive a smaller file allowance.
#[test]
fn suite_cutoffs_preserve_independent_read_failures() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("suite-cutoff.test.ts");
    let source = include_str!("../../tests/fixtures/table-allowance/suite-cutoff.test.ts");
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
        run.tables.suite_rows_used = super::table_frames::MAX_FILE_SUITE_FRAMES - remaining;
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
fn table_case_allowance_preserves_standalone_duplicates() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("rows.test.ts");
    let source = include_str!("../../fixtures/oracle/table-row-allowance/rows.test.ts");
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
        run.tables.cases_used = super::MAX_TABLE_CASES_PER_FILE - remaining;
        let corpus = super::read_parsed(module, setting, &mut run, None).unwrap();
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
    run.tables.cases_used = super::MAX_TABLE_CASES_PER_FILE;
    let fresh = file(&path, source, setting, &mut run).unwrap();
    assert_eq!(fresh.tests.len(), 6);
    assert!(fresh.tests.iter().all(|case| case.exclusion.is_none()));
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
    let corpus = super::read_parsed(
        crate::corpus::runners::Module {
            path: &path,
            source,
            parsed: &parsed,
        },
        setting,
        &mut run,
        None,
    )
    .unwrap();
    let cases = corpus.tests;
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

    let fresh = file(&path, source, setting, &mut run).unwrap();
    assert_eq!(fresh.tests.len(), 4);
    assert!(fresh.tests.iter().all(|case| case.trace_complete));
}

/// Analyze one input with a deliberately small binding allowance.
fn with_binding_allowance(path: &Path, source: &str, limit: usize) -> FileCorpus {
    let parsed = crate::lang::parse(path, source).unwrap();
    let mut run = Run {
        binding_work: crate::behavior::BindingWork::with_limit(limit),
        ..Run::default()
    };
    super::read_parsed(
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
fn with_trace_rule(enabled: Option<crate::model::Rule>) -> crate::config::Config {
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

/// Rows with distinct inputs still belong to a single registration and cannot pair with each other.
#[test]
fn binding_limit_on_rows_of_one_declaration_keeps_the_run_complete() {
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
fn unsupported_trace_shape_alone_leaves_the_run_complete() {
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
fn binding_limit_skips_trace_rules_only_in_the_exhausted_file() {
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

/// A partially traced table must still cover a standalone declaration matching its missing row.
#[test]
fn partial_table_keeps_its_covered_parameterization_cases() {
    use crate::model::Rule;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("coverage.test.ts");
    let source = "import { test, expect } from 'vitest'; test('standalone', () => { const [x] = [2]; expect(x).toBe(2); }); test.each([1, 2])('row %i', n => { const [x] = [n]; expect(x).toBe(n); });";
    for (allowance, refused) in [(100, 0), (4, 1)] {
        let cases = with_binding_allowance(&path, source, allowance).tests;
        assert_eq!(cases.len(), 3);
        assert_eq!(
            cases.iter().filter(|case| case.binding_limited).count(),
            refused
        );
        let rule = Rule::ParameterizationCandidate;
        let report = crate::rules::run(&[(path.clone(), cases)], &with_trace_rule(Some(rule)));
        assert!(
            !report.findings.iter().any(|finding| finding.rule == rule),
            "standalone already covered, allowance {allowance}"
        );
        assert_eq!(report.binding_scan_exhausted, refused != 0);
    }
}

/// The owned mixed-rule case keeps exact findings when only trace comparisons lose their budget.
#[test]
fn binding_work_keeps_owned_exact_findings_at_exhaustion() {
    use crate::model::Rule;
    let source = concat!(
        "test.each`value\n${1}`('unbound input', () => { const [a, b] = [1, 1]; expect(this).toBe(this); });\n",
        include_str!("../../fixtures/recall/mixed-duplicate-test-and-subsumed/cart.test.ts")
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cart.test.ts");
    let parsed = crate::lang::parse(&path, source).unwrap();
    let setting = Setting::vitest5(dir.path());
    for (limit, subsets) in [(8, 1), (0, 0)] {
        let mut run = Run::default();
        // Start the fixture at the tail of a file's production allowance.
        run.binding_work.spend(256 * 1024 - limit).unwrap();
        let corpus = super::read_parsed(
            crate::corpus::runners::Module {
                path: &path,
                source,
                parsed: &parsed,
            },
            setting,
            &mut run,
            None,
        )
        .unwrap();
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
        let mut engine = Engine::default();
        let (excluded, _) = engine.record(RecordRead {
            relative: &path,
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
        let files = engine.take_files();
        for enabled in [
            None,
            Some(Rule::NearDuplicateTest),
            Some(Rule::SubsumedTest),
            Some(Rule::ParameterizationCandidate),
        ] {
            let report = crate::rules::run(&files, &with_trace_rule(enabled));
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
        let outcome = crate::rules::run(&files, &subsumption_config());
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
}

/// Diagnostic hook collection re-reads a runner without changing the caller's trace eligibility.
#[test]
fn binding_work_is_independent_of_imported_hook_diagnostics() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("case.test.ts");
    let helper = "import { beforeEach, test, expect } from 'vitest';
        let ready = 0;
        export function install() { beforeEach(() => { ready = 1; });
          test('expanded', () => { const [left, right] = [1, 1]; expect(left).toBe(right); }); }";
    fs::write(dir.path().join("helper.ts"), helper).unwrap();
    for (invoke, diagnostics, admitted) in [
        ("install();", false, true),
        ("install();", true, true),
        ("describe('scope', () => { install(); });", true, false),
    ] {
        let source = format!("import {{ test, describe, expect }} from 'vitest'; import {{ install }} from './helper';
            {invoke} test('later', () => {{ const [left, right] = [1, 1]; expect(left).toBe(right); }});");
        fs::write(&path, &source).unwrap();
        let parsed = crate::lang::parse(&path, &source).unwrap();
        let mut run = Run {
            diagnostics,
            binding_work: crate::behavior::BindingWork::with_limit(if admitted { 6 } else { 3 }),
            diagnostic_binding_work: crate::behavior::BindingWork::with_limit(2),
            ..Run::default()
        };
        let corpus = super::read_parsed(
            crate::corpus::runners::Module {
                path: &path,
                source: &source,
                parsed: &parsed,
            },
            Setting::vitest5(dir.path()),
            &mut run,
            None,
        )
        .unwrap();
        assert_eq!(corpus.tests.len(), 2, "{diagnostics}");
        assert_eq!(
            corpus.diagnostic_hooks.len(),
            usize::from(admitted && diagnostics)
        );
        assert!(
            corpus.diagnostic_hooks.iter().all(|(_, hook)| hook
                .views
                .as_ref()
                .is_some_and(|views| views.trace.is_some())),
            "the emitted hook keeps its trace"
        );
        assert_eq!(
            run.diagnostic_binding_work,
            crate::behavior::BindingWork::with_limit(2),
            "the hook needs no binding visits and the diagnostic pass discards its test traces"
        );
        let complete: Vec<_> = corpus
            .tests
            .iter()
            .filter(|test| test.exclusion.is_none() && test.trace_complete)
            .collect();
        assert_eq!(
            complete.len(),
            if admitted { 2 } else { 1 },
            "{invoke}, diagnostics {diagnostics}"
        );
        assert!(complete
            .iter()
            .any(|test| test.title.as_deref() == Some("later")));
    }
}

/// An uncertain imported registration excludes its calls and their direct neighbors.
fn assert_unproved_registration_corpus(corpus: &FileCorpus, wrappers: usize) {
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

/// The same owned default expression is accounted without dropping an independent duplicate.
#[test]
fn default_expression_keeps_owned_exclusions_and_positive_findings() {
    let files = [
        (
            "case.test.ts",
            include_str!("../../fixtures/oracle/default-registration/case.test.ts"),
        ),
        (
            "control.test.ts",
            include_str!("../../fixtures/oracle/default-registration/control.test.ts"),
        ),
        (
            "values.ts",
            include_str!("../../fixtures/oracle/default-registration/values.ts"),
        ),
    ];
    assert_owned_registration_values(&files, 2);
}

/// Logical result operands use the same source in the runtime oracle and eligibility checks.
#[test]
fn logical_registration_keeps_owned_exclusions_and_positive_findings() {
    let files = [
        (
            "case.test.ts",
            include_str!("../../fixtures/oracle/logical-registration/case.test.ts"),
        ),
        (
            "control.test.ts",
            include_str!("../../fixtures/oracle/logical-registration/control.test.ts"),
        ),
        (
            "values.ts",
            include_str!("../../fixtures/oracle/logical-registration/values.ts"),
        ),
    ];
    assert_owned_registration_values(&files, 10);
}

/// The owned single-provider load adds one record and keeps the direct duplicate eligible.
#[test]
fn single_conditional_namespace_load_keeps_owned_duplicate() {
    let inputs = [
        (
            "conditional.test.ts",
            include_str!("../../fixtures/oracle/conditional-namespace-load/conditional.test.ts"),
        ),
        (
            "barrel.ts",
            include_str!("../../fixtures/oracle/conditional-namespace-load/barrel.ts"),
        ),
        (
            "helper.ts",
            include_str!("../../fixtures/oracle/conditional-namespace-load/helper.ts"),
        ),
    ];
    let [corpus] = corpora(&inputs, &["conditional.test.ts"])
        .try_into()
        .unwrap();
    assert_eq!(corpus.tests.len(), 3);
    assert_eq!(
        corpus.exclusions().get(&Exclusion::RegisteredElsewhere),
        Some(&1)
    );
    assert_eq!(
        corpus
            .sites
            .iter()
            .map(|site| (site.kind, site.line))
            .collect::<Vec<_>>(),
        [("module-load", 2), ("test", 4), ("test", 5)]
    );
    let outcome = owned_findings("conditional.test.ts", corpus);
    assert_eq!(outcome.findings.len(), 1);
    assert_eq!(outcome.findings[0].rule, crate::model::Rule::DuplicateTest);
    assert_eq!(
        outcome.findings[0].titles,
        ["conditional namespace left", "conditional namespace right"]
    );
}

/// Wider helpers use the same shared syntax evidence as skipped registration operands.
#[test]
fn shallow_module_syntax_supports_conditional_loads() {
    let root = include_str!("../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let barrel = include_str!("../../fixtures/oracle/conditional-namespace-load/barrel.ts");
    let owned = include_str!("../../fixtures/oracle/conditional-namespace-load/helper.ts");
    for (count, loads) in [(0, 1), (512, 1), (4096, 0)] {
        let helper = format!("{}{owned}", "0;".repeat(count));
        assert_owned_conditional_namespace_route(
            &[
                ("conditional.test.ts", root),
                ("barrel.ts", barrel),
                ("helper.ts", &helper),
            ],
            loads,
        );
    }
    for invalid in [
        include_str!("../../tests/fixtures/conditional-namespace-load/semantic-early-error.txt"),
        include_str!("../../tests/fixtures/conditional-namespace-load/invalid-regex.txt"),
        include_str!("../../tests/fixtures/conditional-namespace-load/nested-static-import.txt"),
    ] {
        assert_conditional_namespace_helper_unproved(&format!("{}{invalid}", "0;".repeat(512)));
    }
    for exports in [
        "export default 1;export default 2;",
        "const item=1;export {item};export {item};",
        include_str!("../../tests/fixtures/conditional-namespace-load/sloppy-block-functions.txt"),
    ] {
        assert_conditional_namespace_helper_unproved(&format!(
            "{}{exports}{owned}",
            "0;".repeat(512)
        ));
    }
}

/// Owned static dependency fixtures preserve the direct duplicate while refusing mocked routes.
#[test]
fn single_conditional_namespace_load_allows_safe_static_dependencies() {
    /// One owned multi-file corpus: the entry to analyze, its files, and the expected loads.
    type DependencyCase<'a> = (&'a str, &'a [(&'a str, &'a str)], usize);
    let helper = include_str!("../../fixtures/oracle/conditional-namespace-load/helper.ts");
    let cases: [DependencyCase; 3] = [
        (
            "dependency.test.ts",
            &[
                (
                    "dependency.test.ts",
                    include_str!("../../fixtures/oracle/conditional-namespace-load/dependency.test.ts"),
                ),
                (
                    "dependency-barrel.ts",
                    include_str!("../../fixtures/oracle/conditional-namespace-load/dependency-barrel.ts"),
                ),
                (
                    "safe-dep.ts",
                    include_str!("../../fixtures/oracle/conditional-namespace-load/safe-dep.ts"),
                ),
                ("helper.ts", helper),
            ],
            1,
        ),
        (
            "alias-mocked.test.ts",
            &[
                (
                    "alias-mocked.test.ts",
                    include_str!("../../fixtures/oracle/conditional-namespace-load/alias-mocked.test.ts"),
                ),
                (
                    "alias-mocked-barrel.ts",
                    include_str!("../../fixtures/oracle/conditional-namespace-load/alias-mocked-barrel.ts"),
                ),
                (
                    "alias-mock.ts",
                    include_str!("../../fixtures/oracle/conditional-namespace-load/alias-mock.ts"),
                ),
                (
                    "mock-alias-api.ts",
                    include_str!("../../fixtures/oracle/conditional-namespace-load/mock-alias-api.ts"),
                ),
                ("helper.ts", helper),
            ],
            0,
        ),
        (
            "dependency-mocked.test.ts",
            &[
                (
                    "dependency-mocked.test.ts",
                    include_str!("../../fixtures/oracle/conditional-namespace-load/dependency-mocked.test.ts"),
                ),
                (
                    "dependency-mocked-barrel.ts",
                    include_str!("../../fixtures/oracle/conditional-namespace-load/dependency-mocked-barrel.ts"),
                ),
                (
                    "mock-helper.ts",
                    include_str!("../../fixtures/oracle/conditional-namespace-load/mock-helper.ts"),
                ),
                ("helper.ts", helper),
            ],
            0,
        ),
    ];
    for (entry, files, loads) in cases {
        let [corpus] = corpora(files, &[entry]).try_into().unwrap();
        assert_conditional_namespace_corpus(entry, corpus, loads);
    }
}

/// Escaped mock aliases, unsafe dependencies, and multi/repeated providers stay unproved.
#[test]
fn single_conditional_namespace_load_refuses_unsafe_dependencies_and_escaped_mocks() {
    let root = include_str!("../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let helper = include_str!("../../fixtures/oracle/conditional-namespace-load/helper.ts");
    let barrel = "import './dep'; export * as helper from './helper';";
    for (dep, loads) in [
        ("export const label = 'ok';", 1),
        ("export function makeLabel() { return 'ok'; }", 1),
        ("const label = 'ok'; export { label };", 1),
        ("export default function makeLabel() { return 'ok'; }", 1),
        ("export default 1;", 1),
        ("import { vi } from 'vitest'; export const mocks = vi;", 0),
        (
            "import { vi } from 'vitest'; const a = vi; export const mocks = a;",
            0,
        ),
        (
            "import { vi } from 'vitest'; const mocks = vi; export { mocks };",
            0,
        ),
        (
            "import { vi } from 'vitest'; const mocks = vi; export default mocks;",
            0,
        ),
        ("import * as v from 'vitest'; export const ns = v;", 0),
        ("export { vi as mocks } from 'vitest';", 0),
        ("export * from 'vitest';", 0),
        ("export * as v from 'vitest';", 0),
        (
            "import { vi } from 'vitest'; const m = 'mock'; vi[m]('./helper', () => ({}));",
            0,
        ),
        ("import { vi } from 'vitest'; vi.resetModules();", 0),
        ("await import('./other'); export {};", 0),
        ("throw new Error('boom');", 0),
        ("export const __vite_ssr_exports__ = 1;", 0),
        ("export const value = Date.now();", 0),
        ("export let value = 1;", 0),
        // A callable `then` on the export surface is invoked by the module runner's
        // thenable check even for a static side-effect import (aborts or hangs collection).
        ("export function then() { return 'x'; }", 0),
        ("function then() { return 'x'; } export { then };", 0),
        ("export const label = 'ok'; export { label as then };", 0),
    ] {
        assert_owned_conditional_namespace_route(
            &[
                ("conditional.test.ts", root),
                ("barrel.ts", barrel),
                ("dep.ts", dep),
                ("other.ts", "export const other = 1;"),
                ("helper.ts", helper),
            ],
            loads,
        );
    }
    // Distinct conditional helpers stay unproved, and so does a namespace re-export declared in
    // the test file itself, which forwards no load of its own. A helper two barrels share is one
    // provider, counted once where the first import that reaches it stands.
    for (test_src, barrel_src) in [
        (
            root,
            "export * as a from './helper'; export * as b from './helper2';",
        ),
        (
            "import { expect, test } from 'vitest'; export * as setup from './safe'; import './barrel';\n\
             test('left', () => expect(11).toBe(11)); test('right', () => expect(11).toBe(11));",
            "export * as helper from './helper';",
        ),
    ] {
        assert_owned_conditional_namespace_route(
            &[
                ("conditional.test.ts", test_src),
                ("barrel.ts", barrel_src),
                ("barrel2.ts", "export * as helper from './helper';"),
                ("safe.ts", "export const label = 'ok';"),
                ("helper.ts", helper),
                ("helper2.ts", helper),
            ],
            0,
        );
    }
    // A dependency with a broken tsconfig.json or syntax error invalidates the load.
    assert_owned_conditional_namespace_route(
        &[
            ("conditional.test.ts", root),
            (
                "barrel.ts",
                "import './sub/dep'; export * as helper from './helper';",
            ),
            ("sub/dep.ts", "export const label = 'ok';"),
            ("sub/tsconfig.json", r#"{"extends":"./missing.json"}"#),
            ("helper.ts", helper),
        ],
        0,
    );
}

/// An unproved dependency skips the relative-source check its link cannot use.
#[test]
fn unproved_dependency_skips_its_relative_source_check() {
    let root = include_str!("../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let helper = include_str!("../../fixtures/oracle/conditional-namespace-load/helper.ts");
    let files = [
        ("conditional.test.ts", root),
        (
            "barrel.ts",
            "import './safe'; import './unsafe'; export * as helper from './helper';",
        ),
        ("safe.ts", "export const label = 'ok';"),
        (
            "unsafe.ts",
            "import { vi } from 'vitest'; export const mocks = vi;",
        ),
        ("helper.ts", helper),
    ];
    let before = crate::lang::UNIQUE_RELATIVE_CHECKS.with(|count| count.get());
    let [corpus] = corpora(&files, &["conditional.test.ts"])
        .try_into()
        .unwrap();
    let checks = crate::lang::UNIQUE_RELATIVE_CHECKS.with(|count| count.get()) - before;
    assert_conditional_namespace_corpus("conditional.test.ts", corpus, 0);
    // The barrel and its proved safe dependency check their links; the helper's namespace
    // re-export answers from a different route, and the mock-alias dependency — which cannot
    // prove safety — skips the metadata work its link admission would discard anyway.
    assert_eq!(checks, 2, "safe links only");
}

/// A candidate-less root leaves its transform config unread; a candidate root reads it.
#[test]
fn candidateless_root_skips_the_transform_config_lookup() {
    // No namespace-load candidate: the broken ancestor config is never looked at.
    let [corpus] = corpora(
        &[
            (
                "plain.test.ts",
                "import { test } from 'vitest'; test('a', () => expect(1).toBe(1));",
            ),
            ("tsconfig.json", r#"{"extends":"./missing.json"}"#),
        ],
        &["plain.test.ts"],
    )
    .try_into()
    .unwrap();
    assert_eq!(corpus.tests.len(), 1);
    assert_eq!(
        crate::lang::TRANSFORM_KNOWN_CHECKS.with(|count| count.get()),
        0,
        "a candidate-less root must not look up its transform config"
    );
    // The same project shape with a working config proves the route, and the root's own
    // config is read as the last gate of its candidate.
    let root = include_str!("../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let helper = include_str!("../../fixtures/oracle/conditional-namespace-load/helper.ts");
    let files = [
        ("conditional.test.ts", root),
        (
            "barrel.ts",
            "import './dep'; export * as helper from './helper';",
        ),
        ("dep.ts", "export const label = 'ok';"),
        ("helper.ts", helper),
    ];
    let [corpus] = corpora(&files, &["conditional.test.ts"])
        .try_into()
        .unwrap();
    assert_conditional_namespace_corpus("conditional.test.ts", corpus, 1);
    assert!(
        crate::lang::TRANSFORM_KNOWN_CHECKS.with(|count| count.get()) > 0,
        "a candidate root reads its transform config"
    );
}

/// A broken tests-directory config withholds the conditional namespace load, and repairing it
/// admits the load; the dependencies at the config-free project root stay provable throughout.
#[test]
fn tests_config_gates_the_conditional_namespace_load() {
    let root_test = "import { expect, test } from 'vitest';\n\
         import '../barrel'\n\
         test('conditional namespace left', () => expect(11).toBe(11));\n\
         test('conditional namespace right', () => expect(11).toBe(11));";
    let helper = include_str!("../../fixtures/oracle/conditional-namespace-load/helper.ts");
    // The dependencies live at the config-free project root, outside the broken root config's
    // directory tree, so only the test root's own check can withhold the load.
    let broken_tests_config = [
        ("tests/conditional.test.ts", root_test),
        ("tests/tsconfig.json", r#"{"extends":"./missing.json"}"#),
        ("barrel.ts", "export * as helper from './helper';"),
        ("helper.ts", helper),
    ];
    let [corpus] = corpora(&broken_tests_config, &["tests/conditional.test.ts"])
        .try_into()
        .unwrap();
    assert_conditional_namespace_corpus("tests/conditional.test.ts", corpus, 0);
    // Repairing only the tests config admits the load.
    let repaired_tests_config = [
        ("tests/conditional.test.ts", root_test),
        ("tests/tsconfig.json", "{}"),
        ("barrel.ts", "export * as helper from './helper';"),
        ("helper.ts", helper),
    ];
    let [corpus] = corpora(&repaired_tests_config, &["tests/conditional.test.ts"])
        .try_into()
        .unwrap();
    assert_conditional_namespace_corpus("tests/conditional.test.ts", corpus, 1);
}

/// A second provider reached only through a root-level star re-export withholds the load,
/// while an inert star dependency keeps the single-provider route admitted.
#[test]
fn two_providers_through_root_star_withhold_the_load() {
    let root = |star: &str| {
        format!(
            "import {{ expect, test }} from 'vitest';\n\
             import './barrel'\n\
             {star}\n\
             test('conditional namespace left', () => expect(11).toBe(11));\n\
             test('conditional namespace right', () => expect(11).toBe(11));"
        )
    };
    let helper = include_str!("../../fixtures/oracle/conditional-namespace-load/helper.ts");
    let helper2 = helper.replace("selected helper case", "selected helper2 case");

    // The star re-export reaches a second conditional namespace provider: withhold.
    let star = root("export * from './other-barrel'");
    let two = [
        ("conditional.test.ts", star.as_str()),
        ("barrel.ts", "export * as helper from './helper'"),
        ("other-barrel.ts", "export * as helper2 from './helper2'"),
        ("helper.ts", helper),
        ("helper2.ts", helper2.as_str()),
    ];
    let [corpus] = corpora(&two, &["conditional.test.ts"]).try_into().unwrap();
    assert_conditional_namespace_corpus("conditional.test.ts", corpus, 0);

    // The same star to an inert dependency leaves the single-provider route admitted.
    let inert = root("export * from './dep'");
    let one = [
        ("conditional.test.ts", inert.as_str()),
        ("barrel.ts", "export * as helper from './helper'"),
        ("dep.ts", "export const label = 'ok';"),
        ("helper.ts", helper),
    ];
    let [corpus] = corpora(&one, &["conditional.test.ts"]).try_into().unwrap();
    assert_conditional_namespace_corpus("conditional.test.ts", corpus, 1);
}

/// The source of the two-case conditional namespace test file, with `statements` between its
/// import of the API and its two tests.
fn conditional_root(statements: &str) -> String {
    format!(
        "import {{ expect, test }} from 'vitest';\n{statements}\n\
         test('conditional namespace left', () => expect(11).toBe(11));\n\
         test('conditional namespace right', () => expect(11).toBe(11));"
    )
}

/// The corpus of the two-case conditional namespace test file `root`, read over `files`.
fn conditional_route(root: String, files: Vec<(&str, String)>) -> FileCorpus {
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

/// A helper that several imports reach is one provider: a registry evaluates a module once, so
/// the load is recorded at the first import that evaluates it and nowhere else.
#[test]
fn provider_identity_counts_a_shared_helper_once() {
    let helper = include_str!("../../fixtures/oracle/conditional-namespace-load/helper.ts");
    let helper2 = helper.replace("selected helper case", "selected helper2 case");
    let barrel = "export * as helper from './helper';";
    for (imports, files, lines) in [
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
        // Two direct imports record both helpers, distinct or not; nothing is withheld.
        (
            "import './helper'\nimport './helper2'",
            vec![("helper2.ts", helper2.as_str())],
            vec![2, 3],
        ),
        // A direct import records the helper's load wherever it stands among the statements
        // that reach it, so a namespace route never leaves the helper unrecorded.
        (
            "import './barrel'\nimport './helper2'\nimport './helper'",
            vec![("helper2.ts", helper2.as_str())],
            vec![3, 4],
        ),
        (
            "import './helper2'\nimport './barrel'\nimport './helper'",
            vec![("helper2.ts", helper2.as_str())],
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
    ] {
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
            ("helper2.ts", helper2.as_str()),
        ],
        &["conditional.test.ts"],
    )
    .try_into()
    .unwrap();
    assert_eq!(corpus.context_refusals, Vec::<Exclusion>::new());
    assert_conditional_namespace_corpus("conditional.test.ts", corpus, 0);
}

/// A relay that registers its own test and namespace-re-exports a conditional helper forwards
/// both: its eager load, and the helper behind the namespace star.
#[test]
fn relay_forwards_its_eager_load_and_its_conditional_provider() {
    let helper = include_str!("../../fixtures/oracle/conditional-namespace-load/helper.ts");
    let route = |imports: &str, files: &[(&str, &str)]| {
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
    };

    // The relay's own registration and the helper it reaches through a namespace star are two
    // loads at one import.
    let corpus = route("import './top'", &[]);
    assert_conditional_namespace_corpus("conditional.test.ts", corpus, 2);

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
            let corpus = route(&imports, &[]);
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

    let shared_registry = route(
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
    let corpus = route(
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
    let corpus = route(
        "import './top'\nimport './other-barrel'",
        &[("other-barrel.ts", "export * as helper from './helper';")],
    );
    assert!(corpus.context_refusals.is_empty());
    assert_conditional_namespace_corpus("conditional.test.ts", corpus, 2);
}

/// Distinct helpers behind namespace routes withhold the load and report what they did not read.
#[test]
fn multiple_conditional_providers_withhold_the_load_and_are_reported() {
    let helper = include_str!("../../fixtures/oracle/conditional-namespace-load/helper.ts");
    let helper2 = helper.replace("selected helper case", "selected helper2 case");
    const BARREL: &str = "export * as helper from './helper';";
    const SECOND: &str = "export * as other from './helper2';";
    // A barrel that namespace-re-exports the first helper, a second one for the other, the helpers.
    let reach: [(&str, &str); 4] = [
        ("barrel.ts", BARREL),
        ("second.ts", SECOND),
        ("helper.ts", helper),
        ("helper2.ts", helper2.as_str()),
    ];
    // The first file is the test file: its two direct tests, `loads` more, and the report
    // only when `reported`.
    let check = |files: &[(&str, &str)], loads: usize, reported: bool| {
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
    };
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
            ("helper2.ts", helper2.as_str()),
        ];
        check(&files, 0, true);
    }

    // A dependency that reaches one helper by a direct import and the other by a namespace
    // star brings both: the load of its own import stands, and the helper behind the star is
    // reported.
    let dep = conditional_root("import './barrel'\nimport './dep'");
    check(
        &[
            ("conditional.test.ts", dep.as_str()),
            ("barrel.ts", BARREL),
            (
                "dep.ts",
                "import './helper2'; export * as helper from './helper';",
            ),
            ("helper.ts", helper),
            ("helper2.ts", helper2.as_str()),
        ],
        1,
        true,
    );
    // An import the analyzer cannot prove withholds the whole route, as every unproved import
    // does: nothing is loaded, and what that dependency reaches behind a namespace star counts
    // toward nothing, so nothing is reported either.
    let unsafe_dep = conditional_root("import './barrel'\nimport './unsafe'");
    check(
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
            ("helper2.ts", helper2.as_str()),
        ],
        0,
        false,
    );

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
        check(&files, 0, false);
    }

    // A route made only of stars the test file declares needs the same proof.
    let stars = conditional_root("export * from '../helper'\nexport * from '../second'");
    for (config, reported) in [(Some(broken), false), (Some("{}"), true), (None, true)] {
        let mut files = vec![("tests/conditional.test.ts", stars.as_str())];
        files.extend(reach[1..].iter().copied());
        files.extend(config.map(|text| ("tests/tsconfig.json", text)));
        check(&files, 0, reported);
    }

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
    check(&files, 0, false);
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
        check(&files, 0, reported);
    }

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
        ("helper2.ts", helper2.as_str()),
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

/// A project configuration admits the namespace load only when it proves that every test file
/// evaluates its imports in a module registry of its own.
#[test]
fn configured_isolation_gates_the_conditional_namespace_load() {
    let root = include_str!("../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let helper = include_str!("../../fixtures/oracle/conditional-namespace-load/helper.ts");
    for (config, loads) in [
        // Vitest's default is a registry per test file.
        ("export default { test: { environment: 'node' } }", 1),
        ("export default {}", 1),
        (
            "export default { test: { testTimeout: 10000, hookTimeout: 0 } };",
            1,
        ),
        ("export default { test: { testTimeout: 10000 * 2 } };", 0),
        ("export default { test: { silent: true } };", 1),
        ("export default { test: { silent: false } };", 1),
        ("export default { test: { silent: !missing() } };", 0),
        (
            "import { /* config */ defineConfig } from 'vitest/config';\n\
             export default defineConfig({ test: { isolate: true } });",
            0,
        ),
        (
            "import { defineConfig as defineConfig } from 'vite';\n\
             export default defineConfig({});",
            0,
        ),
        (
            "import { defineConfig } from 'v\\u0069te';\nexport default defineConfig({});",
            0,
        ),
        (
            "import { defineConfig } from 'vite';\nexport default defineConfig<{}>({});",
            0,
        ),
        (
            "import { defineConfig } from 'vite';\nexport default defineConfig({},);",
            0,
        ),
        (
            "import { defineConfig } from 'vite';\nexport default defineConfig({} /* , */);",
            1,
        ),
        (
            "import { defineConfig } from 'vite';\nexport default defineConfig({});\nexport {};",
            0,
        ),
        (
            "import { defineConfig } from 'vite';\nexport {};\nexport default defineConfig({});",
            1,
        ),
        (
            "import { defineConfig } from 'vite';\nexport default defineConfig(/* config */ {});",
            1,
        ),
        (
            "import { defineConfig } from 'vite';\n\
             export default defineConfig({ test: { setupFiles: [/* none */] } });",
            0,
        ),
        (
            "import { defineConfig } from 'vite';\n\
             export default defineConfig({ test: { environment: /* default */ 'node' } });",
            0,
        ),
        (
            "import { defineConfig } from 'vite';\n\
             export default defineConfig({ test: { setupFiles: [], environment: 'node' } });",
            1,
        ),
        (
            "export default { test: { setupFiles: [/* none */], environment: /* default */ 'node' } };",
            1,
        ),
        (
            "import { defineConfig as config } from 'vite';\n\
             export default config({ test: { isolate: true } });",
            0,
        ),
        (
            "import { defineConfig as __vite_injected_original_dirname } from 'vite';\n\
             export default __vite_injected_original_dirname({});",
            0,
        ),
        ("throw new Error('config failed');\nexport default {}", 0),
        ("export default { test: { retry: missing() } }", 0),
        (
            "export default { test: { globalSetup: ['./setup.ts'] } }",
            0,
        ),
        (
            "import { defineConfig } from 'vitest/config'\n\
             export default defineConfig({ test: { isolate: true } })",
            1,
        ),
        // A type specifier beside the wrapper binds nothing of the wrapper's own.
        (
            "import { defineConfig, type UserConfig } from 'vitest/config'\n\
             export default defineConfig({ test: { isolate: true } })",
            1,
        ),
        ("export default { isolate: true }", 1),
        ("export default { test: { isolate: false } }", 0),
        ("export default { isolate: false }", 0),
        (
            "export default { isolate: true, test: { isolate: false } }",
            0,
        ),
        ("export default { test: { isolate: process.env.CI } }", 0),
        ("export default { test: { isolate: true && false } }", 0),
        (
            "export default { test: { isolate: true ? false : true } }",
            0,
        ),
        ("export default { test: { isolate: true as boolean } }", 0),
        (
            "const isolate = false;\nexport default { test: { isolate } }",
            0,
        ),
        ("export default { test: { 'isolate': false } }", 0),
        (
            "const base = { isolate: false };\nexport default { test: { ...base } }",
            0,
        ),
        (
            "export default { test: { get isolate() { return false } } }",
            0,
        ),
        ("export default { test: { pool: 'vmThreads' } }", 0),
        ("export default { test: { pool } }", 0),
        ("export default { test: { pool: 'forks' } }", 1),
        ("export default { test: { browser: { enabled: true } } }", 0),
        ("export default { test: { extends: './base.ts' } }", 0),
        ("export default { extends: './base.ts' }", 0),
        ("export default { test: { projects: ['packages/*'] } }", 0),
        // A plugin, an alias or a resolve option can redirect what an import evaluates to.
        ("export default { plugins: [react()], test: {} }", 0),
        (
            "export default { test: { alias: { './helper': './empty' } } }",
            0,
        ),
        (
            "export default { resolve: { extensions: ['.js'] }, test: {} }",
            0,
        ),
        (
            "export default { test: { poolOptions: { threads: { isolate: false } } } }",
            0,
        ),
        // The default export is the file's last statement, and one object literal.
        (
            "export default mergeConfig({ test: {} }, { test: { isolate: false } })",
            0,
        ),
        (
            "export default { test: {} } && { test: { isolate: false } }",
            0,
        ),
        (
            "export default { test: { pool: 'forks' && 'vmThreads' } }",
            0,
        ),
        (
            "export default { test: { isolate: true } }\nexport const later = 1;",
            0,
        ),
        // A setup file runs in the test file's registry before it, and can mock the helper.
        ("export default { test: { setupFiles: ['./setup.ts'] } }", 0),
        ("export default { test: { setupFiles: [] } }", 1),
        (
            "export default { test: { experimental: { vmThreads: true } } }",
            0,
        ),
        (
            "export default { test: { poolMatchGlobs: [['**/*.test.ts', 'vmThreads']] } }",
            0,
        ),
        // A custom runner collects a file its own way.
        ("export default { test: { runner: './custom.ts' } }", 0),
        ("export default { test: { typecheck: { only: true } } }", 0),
        ("export default { then: (done) => done({}) }", 0),
        // The configuration object holds nothing but the framework's own object: an asset
        // rule would serve the helper as a file.
        (
            "export default { assetsInclude: ['**/helper.ts'], test: {} }",
            0,
        ),
        // One of the project's own environments runs its setup before the test file.
        (
            "export default { test: { environment: './custom-env.ts' } }",
            0,
        ),
        ("export default { test: { environment: 'happy-dom' } }", 1),
        // A dependency option can hand the helper to the runtime's own loader, which resolves
        // the helper's own imports its own way.
        (
            "export default { test: { deps: { moduleDirectories: ['src'] } } }",
            0,
        ),
        (
            "export default { test: { server: { deps: { external: ['./helper'] } } } }",
            0,
        ),
        // Another line terminator ends a comment the mask reads to its line feed.
        (
            "export default { test: { // note\r isolate: false,\n } }",
            0,
        ),
        ("export default ({ mode }) => ({ test: {} })", 0),
        ("export default { test: { testNamePattern: /a/ } }", 0),
        ("module.exports = { test: { isolate: false } }", 0),
        ("export default { test: { isolate: false", 0),
        ("export default { test: 1 }", 0),
    ] {
        assert_configured_conditional_namespace_route(
            &[
                ("conditional.test.ts", root),
                ("barrel.ts", "export * as helper from './helper';"),
                ("helper.ts", helper),
                ("vitest.config.ts", config),
            ],
            loads,
        );
    }
    for (name, config, loads) in [
        ("vitest.config.mts", "'use strict';\nexport default {};", 1),
        (
            "vitest.config.cts",
            "export default { test: { isolate: true } };",
            1,
        ),
        (
            "vitest.config.cts",
            "import { defineConfig } from 'vitest/config';\n\
             export default defineConfig({ test: { isolate: true } });",
            1,
        ),
        (
            "vitest.config.cjs",
            "export default { test: { isolate: true } };",
            0,
        ),
    ] {
        assert_configured_conditional_namespace_route(
            &[
                ("conditional.test.ts", root),
                ("barrel.ts", "export * as helper from './helper';"),
                ("helper.ts", helper),
                (name, config),
            ],
            loads,
        );
    }
    // A configuration above the test file governs it as well, and a workspace resolves
    // isolation per member.
    let nested = "import { expect, test } from 'vitest';\n\
                  import '../barrel'\n\
                  test('conditional namespace left', () => expect(11).toBe(11));\n\
                  test('conditional namespace right', () => expect(11).toBe(11));";
    let governed = |config: (&str, &str)| {
        let files = [
            ("tests/conditional.test.ts", nested),
            ("barrel.ts", "export * as helper from './helper';"),
            ("helper.ts", helper),
            config,
        ];
        let [corpus] = corpora(&files, &["tests/conditional.test.ts"])
            .try_into()
            .unwrap();
        assert_conditional_namespace_corpus("tests/conditional.test.ts", corpus, 0);
    };
    governed((
        "vitest.config.ts",
        "export default { test: { isolate: false } }",
    ));
    governed(("vitest.workspace.ts", "[]"));
    governed(("vitest.projects.json", "[]"));
    // A configuration above the test file that proves isolation admits the load.
    let files = [
        ("tests/conditional.test.ts", nested),
        ("barrel.ts", "export * as helper from './helper';"),
        ("helper.ts", helper),
        ("vitest.config.ts", "export default {}"),
    ];
    let [corpus] = corpora(&files, &["tests/conditional.test.ts"])
        .try_into()
        .unwrap();
    assert_conditional_namespace_corpus("tests/conditional.test.ts", corpus, 1);

    // A configuration above the analysis root is not this analysis's to read: one there
    // withholds the proof, though the same file inside the root proves it.
    let local = "import { expect, test } from 'vitest';\n\
                 import './barrel'\n\
                 test('conditional namespace left', () => expect(11).toBe(11));\n\
                 test('conditional namespace right', () => expect(11).toBe(11));";
    for (config, loads) in [("vitest.config.ts", 0), ("tests/vitest.config.ts", 1)] {
        let [corpus] = runs_under(
            "tests",
            &[
                ("tests/conditional.test.ts", local),
                ("tests/barrel.ts", "export * as helper from './helper';"),
                ("tests/helper.ts", helper),
                (config, "export default {}"),
            ],
            &[&["conditional.test.ts"]],
        )
        .remove(0)
        .try_into()
        .unwrap();
        assert_conditional_namespace_corpus("conditional.test.ts", corpus, loads);
    }

    // Nothing but a regular file is a configuration: a symbolic link of that name, even to a
    // file of the project that proves isolation, proves nothing.
    let dir = tempfile::tempdir().unwrap();
    for (path, source) in [
        ("tests/conditional.test.ts", nested),
        ("barrel.ts", "export * as helper from './helper';"),
        ("helper.ts", helper),
        ("shared.ts", "export default {}"),
    ] {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }
    if !crate::confine::try_symlink(
        &dir.path().join("shared.ts"),
        &dir.path().join("vitest.config.ts"),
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
    assert_conditional_namespace_corpus("tests/conditional.test.ts", corpus, 0);
}

/// Supported Vite config loaders can reject an injected prelude before a hashbang.
#[test]
fn conditional_isolation_withholds_hashbang_config() {
    let root = include_str!("../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let helper = include_str!("../../fixtures/oracle/conditional-namespace-load/helper.ts");
    for config in [
        "#!/usr/bin/env node\nexport default {};",
        "\u{feff}#!/usr/bin/env node\nexport default {};",
    ] {
        assert_owned_conditional_namespace_route(
            &[
                ("conditional.test.ts", root),
                ("barrel.ts", "export * as helper from './helper';"),
                ("helper.ts", helper),
                ("vitest.config.ts", config),
            ],
            0,
        );
    }
}

/// A project package or a declared replacement cannot prove wrapper identity.
#[test]
fn conditional_isolation_refuses_project_wrappers() {
    let root = include_str!("../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let helper = include_str!("../../fixtures/oracle/conditional-namespace-load/helper.ts");
    for (package, config, loads) in [
        (
            r#"{"name":"vite","type":"module","exports":"./wrapper.mjs"}"#,
            "import { defineConfig } from 'vite';\nexport default defineConfig({});",
            0,
        ),
        (
            r#"{"name":"vitest","type":"module","exports":{"./config":"./wrapper.mjs"}}"#,
            "import { defineConfig } from 'vitest/config';\nexport default defineConfig({});",
            0,
        ),
        (
            r#"{"name":"owned-project","type":"module","devDependencies":{"vite":"npm:owned-wrapper@1.0.0"}}"#,
            "import { defineConfig } from 'vite';\nexport default defineConfig({});",
            0,
        ),
        (
            r#"{"name":"owned-project","type":"module","devDependencies":{"vite":"fork.tar"}}"#,
            "import { defineConfig } from 'vite';\nexport default defineConfig({});",
            0,
        ),
        (
            r#"{"name":"owned-project","type":"module","devDependencies":{"vite":"fork.TGZ"}}"#,
            "import { defineConfig } from 'vite';\nexport default defineConfig({});",
            0,
        ),
        (
            r#"{"name":"owned-project","type":"module","devDependencies":{"vite":"fork.TaR.Gz"}}"#,
            "import { defineConfig } from 'vite';\nexport default defineConfig({});",
            0,
        ),
        (
            r#"{"name":"owned-project","type":"module","devDependencies":{"vite":"^8.3.4"}}"#,
            "import { defineConfig } from 'vite';\nexport default defineConfig({});",
            1,
        ),
    ] {
        assert_configured_conditional_namespace_route(
            &[
                ("conditional.test.ts", root),
                ("barrel.ts", "export * as helper from './helper';"),
                ("helper.ts", helper),
                ("vitest.config.ts", config),
                ("package.json", package),
                (
                    "wrapper.mjs",
                    "export function defineConfig() { return { test: { isolate: false } } }",
                ),
            ],
            loads,
        );
    }
}

/// A BOM accepted by the config loader retains the named wrapper's isolation proof.
#[test]
fn conditional_isolation_accepts_package_manifest_bom() {
    let root = include_str!("../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let helper = include_str!("../../fixtures/oracle/conditional-namespace-load/helper.ts");
    assert_configured_conditional_namespace_route(
        &[
            ("conditional.test.ts", root),
            ("barrel.ts", "export * as helper from './helper';"),
            ("helper.ts", helper),
            (
                "vitest.config.ts",
                "import { defineConfig } from 'vite';\nexport default defineConfig({});",
            ),
            (
                "package.json",
                "\u{feff}{\"name\":\"owned-project\",\"type\":\"module\"}",
            ),
        ],
        1,
    );
}

/// The old wrapper layout admits comments before a string option's colon.
#[test]
fn conditional_isolation_retains_string_option_key_comments() {
    for (name, value) in [("environment", "node"), ("pool", "forks")] {
        for (option, loads) in [
            (format!("{name} /* : explanation */: '{value}'"), 1),
            (format!("{name}: /* explanation */ '{value}'"), 0),
        ] {
            let config = format!(
                "import {{ defineConfig }} from 'vite';\n\
                 export default defineConfig({{ test: {{ {option} }} }});"
            );
            assert_wrapped_conditional_namespace_route(&config, loads);
        }
    }
}

/// A wrapper import keeps the whitespace accepted by the previous scanner.
#[test]
fn conditional_isolation_preserves_wrapper_import_whitespace() {
    for (gap, loads) in [(" ", 1), ("\t", 1), ("\u{00a0}", 0)] {
        let config = format!(
            "import {{ defineConfig }} from{gap}'vite';\nexport default defineConfig({{}});"
        );
        assert_wrapped_conditional_namespace_route(&config, loads);
    }
}

/// Runtime wrappers retain the line endings accepted by the original proof.
#[test]
fn conditional_isolation_preserves_wrapper_line_endings() {
    for (newline, loads) in [
        ("\n", 1),
        ("\r\n", 1),
        ("\r", 0),
        ("\u{2028}", 0),
        ("\u{2029}", 0),
    ] {
        let config = format!(
            "import {{ defineConfig }} from 'vite';{newline}export default defineConfig({{}});"
        );
        assert_wrapped_conditional_namespace_route(&config, loads);
    }
}

/// Literal discovery filters only select the entry files whose registrations can be analyzed.
#[test]
fn conditional_isolation_preserves_literal_discovery_filters() {
    for (filters, loads) in [
        ("include: ['**/*.test.ts'], exclude: ['other/**']", 1),
        ("exclude: []", 1),
        ("include: [...['**/*.test.ts']]", 0),
        ("include: ['**/*.test.ts', , 'other/**']", 0),
        ("exclude: ['other/**', 0]", 0),
        ("include: patterns()", 0),
    ] {
        let config = format!(
            "import {{ defineConfig }} from 'vite';\n\
             export default defineConfig({{ test: {{ {filters} }} }});"
        );
        assert_wrapped_conditional_namespace_route(&config, loads);
    }
}

/// Empty wrapper execution arrays accept the original whitespace spellings.
#[test]
fn conditional_isolation_preserves_empty_array_whitespace() {
    for name in ["setupFiles", "globalSetup", "execArgv"] {
        for (contents, loads) in [("\t ", 1), ("\u{feff}", 1), ("\u{00a0}", 0), ("/* c */", 0)] {
            let config = format!(
                "import {{ defineConfig }} from 'vite';\n\
                 export default defineConfig({{ test: {{ {name}: [{contents}] }} }});"
            );
            assert_wrapped_conditional_namespace_route(&config, loads);
        }
    }
}

/// Exercise the stock wrapper on the owned conditional namespace fixture.
fn assert_wrapped_conditional_namespace_route(config: &str, loads: usize) {
    assert_configured_conditional_namespace_route(
        &[
            (
                "conditional.test.ts",
                include_str!(
                    "../../fixtures/oracle/conditional-namespace-load/conditional.test.ts"
                ),
            ),
            (
                "barrel.ts",
                include_str!("../../fixtures/oracle/conditional-namespace-load/barrel.ts"),
            ),
            (
                "helper.ts",
                include_str!("../../fixtures/oracle/conditional-namespace-load/helper.ts"),
            ),
            ("vitest.config.ts", config),
        ],
        loads,
    );
}

/// A hoisted dependency can supply the wrapper even when a nested package has a manifest.
#[test]
fn conditional_isolation_checks_hoisted_wrapper_declarations() {
    let root = include_str!("../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let helper = include_str!("../../fixtures/oracle/conditional-namespace-load/helper.ts");
    for (manifest, loads) in [
        (
            r#"{"name":"owned-workspace","private":true,"workspaces":["packages/*"],"devDependencies":{"vite":"npm:owned-wrapper@1.0.0"}}"#,
            0,
        ),
        (
            r#"{"name":"owned-workspace","private":true,"workspaces":["packages/*"],"devDependencies":{"vite":"^8.3.4"}}"#,
            1,
        ),
    ] {
        let path = "packages/member/conditional.test.ts";
        let files = [
            (path, root),
            (
                "packages/member/barrel.ts",
                "export * as helper from './helper';",
            ),
            ("packages/member/helper.ts", helper),
            (
                "packages/member/package.json",
                r#"{"name":"owned-member","type":"module"}"#,
            ),
            (
                "packages/member/vitest.config.ts",
                "import { defineConfig } from 'vite';\nexport default defineConfig({});",
            ),
            ("package.json", manifest),
        ];
        let directory = config_scope_fixture();
        let [corpus] = runs_at(directory.path(), "", &files, &[&[path]])
            .remove(0)
            .try_into()
            .unwrap();
        assert_conditional_namespace_corpus(path, corpus, loads);
        let [narrow] = runs_at(
            directory.path(),
            "packages/member",
            &files,
            &[&["conditional.test.ts"]],
        )
        .remove(0)
        .try_into()
        .unwrap();
        assert_conditional_namespace_corpus("conditional.test.ts", narrow, 0);
    }
}

/// Wrapper links stay in a governing dependency directory within the selected analysis root.
#[test]
#[cfg_attr(windows, ignore = "requires permission to create directory symlinks")]
fn conditional_isolation_confines_installed_wrapper_links() {
    const STOCK: &[u8] = br#"{"name":"vite","type":"module","exports":"./index.js"}"#;
    const REPLACEMENT: &[u8] =
        br#"{"name":"other-wrapper","type":"module","exports":"./index.js"}"#;
    let store = "node_modules/.pnpm/vite@8.3.4/node_modules/vite";
    for (package_dir, link_manifest, manifest, workspace_loads, member_loads) in [
        ("packages/vite", false, STOCK, 0, 0),
        ("packages/app/node_modules/.store/vite", false, STOCK, 1, 1),
        (store, false, STOCK, 1, 0),
        (store, false, REPLACEMENT, 0, 0),
        (store, false, b"{}", 0, 0),
        (store, false, b"{", 0, 0),
        (store, false, b"\xff", 0, 0),
        ("packages/other/node_modules/vite", false, STOCK, 0, 0),
        ("packages/vite", true, STOCK, 0, 0),
    ] {
        let directory = config_scope_fixture_with(|root| {
            prepare_linked_wrapper(root, package_dir, link_manifest, manifest)
        });
        let root = directory.path();
        let member = root.join("packages/app");
        let path = member.join("conditional.test.ts");
        let source = fs::read_to_string(&path).unwrap();
        for (scope, relative, loads) in [
            (root, "packages/app/conditional.test.ts", workspace_loads),
            (member.as_path(), "conditional.test.ts", member_loads),
        ] {
            let corpus =
                file(&path, &source, Setting::vitest5(scope), &mut Run::default()).unwrap();
            assert_conditional_namespace_corpus(relative, corpus, loads);
        }
    }
}

/// Write the member's test inputs and create the installed wrapper link on the same filesystem.
fn prepare_linked_wrapper(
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
            include_str!("../../fixtures/oracle/conditional-namespace-load/conditional.test.ts"),
        ),
        (
            "helper.ts",
            include_str!("../../fixtures/oracle/conditional-namespace-load/helper.ts"),
        ),
        (
            "barrel.ts",
            include_str!("../../fixtures/oracle/conditional-namespace-load/barrel.ts"),
        ),
        (
            "vitest.config.ts",
            include_str!(
                "../../tests/fixtures/conditional-namespace-load/linked-wrapper-config.ts"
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

/// Ancestor metadata can withhold isolation without rejecting an otherwise readable baseline.
#[test]
fn conditional_isolation_probes_ancestor_manifest_without_rejecting_baseline() {
    let source =
        include_str!("../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let config =
        include_bytes!("../../tests/fixtures/conditional-namespace-load/linked-wrapper-config.ts");
    let limit = crate::framework::vitest::config::MAX_CONFIG_SOURCE_BYTES as usize;
    let large = vec![b' '; limit + 1];
    let relative = "packages/app/conditional.test.ts";
    for (manifest, loads) in [
        (br#"{"devDependencies":{"vite":"^8.3.4"}}"#.as_slice(), 1),
        (
            br#"{"devDependencies":{"vite":"npm:other-wrapper@1.0.0"}}"#.as_slice(),
            0,
        ),
        (b"\xff", 0),
        (b"{", 0),
        (large.as_slice(), 0),
    ] {
        let directory = crate::modes::tests::repository_with(&[
            ("package.json", manifest),
            ("packages/app/package.json", b"{}"),
            ("packages/app/vitest.config.ts", config),
            (relative, source.as_bytes()),
            (
                "packages/app/barrel.ts",
                include_bytes!("../../fixtures/oracle/conditional-namespace-load/barrel.ts"),
            ),
            (
                "packages/app/helper.ts",
                include_bytes!("../../fixtures/oracle/conditional-namespace-load/helper.ts"),
            ),
        ]);
        let root = directory.path().canonicalize().unwrap();
        let view =
            std::sync::Arc::new(crate::modes::RevisionFiles::load(&root, "HEAD", None).unwrap());
        for sources in [
            crate::lang::Sources::default(),
            crate::lang::Sources::committed(view.clone()),
        ] {
            let corpus = file(
                &root.join(relative),
                source,
                Setting::vitest5(&root),
                &mut Run::with_sources(sources),
            )
            .unwrap();
            assert_conditional_namespace_corpus(relative, corpus, loads);
        }
        assert!(
            view.ensure_readable().is_ok(),
            "ancestor metadata rejected the baseline"
        );
    }
}

/// Vitest loads the first configuration a directory holds in its own order, `vitest.config`
/// before `vite.config`, so the one it passes over is not read for isolation.
#[test]
fn shadowed_configuration_is_not_read_for_isolation() {
    let root = include_str!("../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let helper = include_str!("../../fixtures/oracle/conditional-namespace-load/helper.ts");
    let barrel = include_str!("../../fixtures/oracle/conditional-namespace-load/barrel.ts");
    for (configs, loads) in [
        // The Vitest configuration governs; the Vite one beside it is never loaded.
        (
            vec![
                ("vitest.config.ts", "export default {}"),
                (
                    "vite.config.ts",
                    "export default { plugins: [react()], test: {} }",
                ),
            ],
            1,
        ),
        (
            vec![
                (
                    "vitest.config.ts",
                    "export default { test: { isolate: false } }",
                ),
                ("vite.config.ts", "export default {}"),
            ],
            0,
        ),
        // Without a Vitest configuration the Vite one is the configuration.
        (vec![("vite.config.ts", "export default {}")], 1),
        (
            vec![(
                "vite.config.ts",
                "export default { plugins: [react()], test: {} }",
            )],
            0,
        ),
        // The same order holds among one name's extensions.
        (
            vec![
                ("vitest.config.ts", "export default {}"),
                (
                    "vitest.config.mts",
                    "export default { test: { isolate: false } }",
                ),
            ],
            1,
        ),
    ] {
        let mut files = vec![
            ("conditional.test.ts", root),
            ("barrel.ts", barrel),
            ("helper.ts", helper),
        ];
        files.extend(configs);
        assert_owned_conditional_namespace_route(&files, loads);
    }
}

/// An inert ?raw dependency never reads its transform config, even with a broken ancestor.
#[test]
fn raw_dependency_skips_the_transform_config_lookup() {
    let before = crate::lang::TRANSFORM_KNOWN_CHECKS.with(|count| count.get());
    let [corpus] = corpora(
        &[
            (
                "raw.test.ts",
                "import { expect, test } from 'vitest';\n\
                 import raw from './sub/asset.ts?raw'\n\
                 test('left', () => expect(raw).toBeDefined());\n\
                 test('right', () => expect(raw).toBeDefined());",
            ),
            ("sub/asset.ts", "export const asset = 'x';"),
            ("sub/tsconfig.json", r#"{"extends":"./missing.json"}"#),
        ],
        &["raw.test.ts"],
    )
    .try_into()
    .unwrap();
    assert_eq!(corpus.tests.len(), 2);
    assert_eq!(
        crate::lang::TRANSFORM_KNOWN_CHECKS.with(|count| count.get()) - before,
        0,
        "an inert ?raw dependency must not look up its transform config"
    );
}

/// A barrel whose own transform config is broken withholds the load its helpers feed.
#[test]
fn broken_barrel_config_withholds_the_load() {
    let root = "import { expect, test } from 'vitest';\n\
                import './sub/barrel'\n\
                test('conditional namespace left', () => expect(11).toBe(11));\n\
                test('conditional namespace right', () => expect(11).toBe(11));";
    let helper = include_str!("../../fixtures/oracle/conditional-namespace-load/helper.ts");
    let files = [
        ("conditional.test.ts", root),
        ("sub/barrel.ts", "export * as helper from '../helper'"),
        ("helper.ts", helper),
        ("sub/tsconfig.json", r#"{"extends":"./missing.json"}"#),
    ];
    let [corpus] = corpora(&files, &["conditional.test.ts"])
        .try_into()
        .unwrap();
    assert_conditional_namespace_corpus("conditional.test.ts", corpus, 0);
}

/// A dependency's own unproved project edge, mock re-export, or receiver escape withholds the load.
#[test]
fn single_conditional_namespace_load_refuses_unproved_dependency_graphs() {
    let root = include_str!("../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let helper = include_str!("../../fixtures/oracle/conditional-namespace-load/helper.ts");
    let barrel = "import './dep'; export * as helper from './helper';";
    for dep in [
        // An unresolved project edge leaves what the dependency evaluates unknown.
        "import './missing'; export const label = 'ok';",
        // A dependency that re-exports the mocking receiver can mock the helper later.
        "export { vi as mocks } from 'vitest';",
        "export * from 'vitest';",
        "export * as v from 'vitest';",
        // An exported alias of the mocking receiver escapes to its consumer.
        "import { vi } from 'vitest'; export const mocks = vi;",
        "import * as vitest from 'vitest'; export const ns = vitest;",
        // An awaited dynamic import in the dependency can install a mock.
        "await import('./mock-helper'); export {}",
        // The dependency reads `import.meta` or requires a module outside the static graph.
        "export const mode = import.meta.env.MODE;",
        "const loaded = require('./other'); export const label = loaded;",
    ] {
        assert_owned_conditional_namespace_route(
            &[
                ("conditional.test.ts", root),
                ("barrel.ts", barrel),
                ("dep.ts", dep),
                ("helper.ts", helper),
                ("mock-helper.ts", "vi.mock('./helper', () => ({}));"),
                ("other.ts", "export const other = 1;"),
            ],
            0,
        );
    }
    // The helper itself importing an opaque project module withholds the load.
    assert_owned_conditional_namespace_route(
        &[
            ("conditional.test.ts", root),
            ("barrel.ts", "export * as helper from './helper';"),
            (
                "helper.ts",
                "import { test } from 'vitest'; import './opaque'; if (true) test('helper', () => {});",
            ),
            ("opaque.ts", "export const value = Date.now();"),
        ],
        0,
    );
}

/// Only a selected ordinary test and the isolated namespace route add a new load.
#[test]
fn single_conditional_namespace_load_requires_proved_evaluation() {
    const ROOT: &str = "import { test } from 'vitest'; import './barrel'; test('root', () => {});";
    const BARREL: &str = "export * as helper from './helper';";
    const SELECTED: &str = "if (true) test('helper', () => {});";
    let cases = [
        (ROOT, BARREL, SELECTED, 1),
        (ROOT, BARREL, "import { it as check } from 'vitest'; if (true) check('helper', () => {});", 1),
        (ROOT, BARREL, "if (false) {} else (test('helper', () => {}));", 1),
        (ROOT, BARREL, "declare const erased: boolean; if ((true as boolean)) { test('helper', () => {}); }", 1),
        (ROOT, BARREL, "if (false) test('helper', () => {});", 0),
        (ROOT, BARREL, "if (Date.now()) test('helper', () => {});", 0),
        (ROOT, BARREL, "function later() { if (true) test('helper', () => {}); }", 0),
        (ROOT, BARREL, "if (true) { const test = () => {}; test(); }", 0),
        (ROOT, BARREL, "if (true) test.each([])('helper', () => {});", 0),
        (ROOT, BARREL, "if (true) test(String(1), () => {});", 0),
        (ROOT, BARREL, "if (true) test('helper', () => {}); throw new Error();", 0),
        (ROOT, BARREL, "import './other'; if (true) test('helper', () => {});", 1),
        (ROOT, "export type * as helper from './helper';", SELECTED, 0),
        (ROOT, "import './other'; export * as helper from './helper';", SELECTED, 1),
        (ROOT, "export * from './other'; export * as helper from './helper';", SELECTED, 1),
        (ROOT, "export * as helper from './helper?raw';", SELECTED, 0),
        (ROOT, "export * as helper from './helper' with { type: 'json' };", SELECTED, 0),
        (ROOT, "export * as helper from './helper' with {};", SELECTED, 0),
        (ROOT, "export * as nested from './inner';", SELECTED, 1),
        (ROOT, "export * as helper from './helper'; export {};", SELECTED, 1),
        (ROOT, "export {}; export * as helper from './helper';", SELECTED, 1),
        (ROOT, "export * as helper from './helper';;", SELECTED, 1),
        (
            ROOT,
            include_str!("../../fixtures/oracle/conditional-namespace-load/empty-export-barrel.ts"),
            SELECTED,
            1,
        ),
        (ROOT, "export * as helper from './helper'; export {} from './other';", SELECTED, 1),
        (ROOT, "export * as helper from './helper'; export const value = 1;", SELECTED, 1),
        (ROOT, "export * as helper from './helper'; export const value = Date.now();", SELECTED, 0),
        (ROOT, BARREL, "test('helper', () => {});", 1),
        ("import './barrel'; import './other'; import { test } from 'vitest'; test('root', () => {});", BARREL, SELECTED, 1),
        ("import './barrel?raw'; import { test } from 'vitest'; test('root', () => {});", BARREL, SELECTED, 0),
        ("import './barrel' with { type: 'json' }; import { test } from 'vitest'; test('root', () => {});", BARREL, SELECTED, 0),
        ("import { helper } from './barrel'; import { test } from 'vitest'; test('root', () => { void helper });", BARREL, SELECTED, 1),
        ("import './barrel'; import { test, vi } from 'vitest'; vi.mock('./helper', () => ({})); test('root', () => {});", BARREL, SELECTED, 0),
        ("import './helper'; import { test } from 'vitest'; test('root', () => {});", BARREL, SELECTED, 1),
    ];
    for (root, barrel, body, loads) in cases {
        let helper = format!("import {{ test }} from 'vitest'; {body}");
        let [corpus] = corpora(
            &[
                ("case.test.ts", root),
                ("barrel.ts", barrel),
                ("inner.ts", BARREL),
                ("helper.ts", &helper),
                ("other.ts", "export const other = 1;"),
            ],
            &["case.test.ts"],
        )
        .try_into()
        .unwrap();
        assert_eq!(corpus.tests.len(), loads + 1, "{root} / {barrel} / {body}");
        assert_eq!(
            corpus
                .exclusions()
                .get(&Exclusion::RegisteredElsewhere)
                .copied()
                .unwrap_or_default(),
            loads,
            "{root} / {barrel} / {body}"
        );
    }
}

/// A transformed dependency can interrupt collection despite the explicit side-effect import.
#[test]
fn single_conditional_namespace_load_refuses_owned_eager_glob() {
    let [corpus] = corpora(
        &[
            (
                "eager-glob.test.ts",
                include_str!("../../fixtures/oracle/conditional-namespace-load/eager-glob.test.ts"),
            ),
            (
                "glob-setup.ts",
                include_str!("../../fixtures/oracle/conditional-namespace-load/glob-setup.ts"),
            ),
            (
                "barrel.ts",
                include_str!("../../fixtures/oracle/conditional-namespace-load/barrel.ts"),
            ),
            (
                "helper.ts",
                include_str!("../../fixtures/oracle/conditional-namespace-load/helper.ts"),
            ),
        ],
        &["eager-glob.test.ts"],
    )
    .try_into()
    .unwrap();
    assert_eq!(corpus.tests.len(), 1);
    assert_eq!(
        corpus.tests[0].title.as_deref(),
        Some("glob retains direct test")
    );
    assert!(!corpus
        .exclusions()
        .contains_key(&Exclusion::RegisteredElsewhere));
}

/// The root and the helper may need runtime imports for expressions in otherwise deferred bodies.
#[test]
fn single_conditional_namespace_load_refuses_implicit_import_syntax() {
    for body in [
        "import.meta.glob('./setup/*.ts', { eager: true })",
        "<div />",
        "<></>",
    ] {
        for in_helper in [false, true] {
            let direct = if in_helper { "0" } else { body };
            let indirect = if in_helper { body } else { "0" };
            let root = format!(
                "import {{ test }} from 'vitest'; import './barrel'; test('root', () => {direct});"
            );
            let helper = format!(
                "import {{ test }} from 'vitest'; if (true) test('helper', () => {indirect});"
            );
            let [corpus] = corpora(
                &[
                    ("case.test.tsx", &root),
                    ("barrel.ts", "export * as helper from './helper';"),
                    ("helper.tsx", &helper),
                ],
                &["case.test.tsx"],
            )
            .try_into()
            .unwrap();
            assert_eq!(corpus.tests.len(), 1, "{body}, in helper: {in_helper}");
            assert_eq!(corpus.tests[0].title.as_deref(), Some("root"));
        }
    }
}

/// A helper cannot register when a named framework export is missing at the linked version.
#[test]
fn single_conditional_namespace_load_refuses_missing_framework_export() {
    assert_conditional_namespace_helper_unproved(include_str!(
        "../../tests/fixtures/conditional-namespace-load/missing-framework-export.ts"
    ));
}

/// Syntax recovered by the parser cannot establish a load even in an unselected arm.
#[test]
fn single_conditional_namespace_load_refuses_recovered_syntax() {
    let helper =
        include_str!("../../tests/fixtures/conditional-namespace-load/recovered-syntax.txt");
    let parsed = crate::lang::parse(std::path::Path::new("helper.ts"), helper).unwrap();
    assert!(parsed.parse_errors > 0);
    assert_conditional_namespace_helper_unproved(helper);
}

/// An early syntax error in an unselected arm still prevents module evaluation.
#[test]
fn single_conditional_namespace_load_refuses_semantic_early_error() {
    let helper =
        include_str!("../../tests/fixtures/conditional-namespace-load/semantic-early-error.txt");
    let parsed = crate::lang::parse(std::path::Path::new("helper.ts"), helper).unwrap();
    assert_eq!(parsed.parse_errors, 0);
    assert_conditional_namespace_helper_unproved(helper);
}

/// Vitest checks hoisted calls even in an unselected arm, including computed identifiers.
#[test]
fn single_conditional_namespace_load_refuses_computed_hoist() {
    assert_conditional_namespace_helper_unproved(include_str!(
        "../../tests/fixtures/conditional-namespace-load/computed-hoisted.ts"
    ));
}

/// A regular expression syntax error in an unselected arm prevents module evaluation.
#[test]
fn single_conditional_namespace_load_refuses_invalid_regex() {
    assert_conditional_namespace_helper_unproved(include_str!(
        "../../tests/fixtures/conditional-namespace-load/invalid-regex.txt"
    ));
}

/// A static import belongs at module scope even when its arm never runs.
#[test]
fn single_conditional_namespace_load_refuses_nested_static_import() {
    let helper =
        include_str!("../../tests/fixtures/conditional-namespace-load/nested-static-import.txt");
    assert_conditional_namespace_helper_unproved(helper);
    assert_conditional_namespace_helper_unproved(&helper.replace("if (true)", "if (false)"));
}

/// TypeScript can erase an empty named import. A bare import still evaluates the barrel.
#[test]
fn single_conditional_namespace_load_refuses_empty_named_import() {
    let root = include_str!("../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let barrel = include_str!("../../fixtures/oracle/conditional-namespace-load/barrel.ts");
    let helper = include_str!("../../fixtures/oracle/conditional-namespace-load/helper.ts");
    for (import, loads) in [
        ("import {} from './barrel'", 0),
        ("import './barrel' with {}", 0),
        ("import /* side effect */ './barrel'", 1),
    ] {
        let root = root.replace("import './barrel'", import);
        assert_owned_conditional_namespace_route(
            &[
                ("conditional.test.ts", &root),
                ("barrel.ts", barrel),
                ("helper.ts", helper),
            ],
            loads,
        );
    }
}

/// A transform may reject a decorator in a callback before the helper can register a test.
#[test]
fn single_conditional_namespace_load_refuses_parameter_decorator() {
    assert_conditional_namespace_helper_unproved(include_str!(
        "../../tests/fixtures/conditional-namespace-load/parameter-decorator.ts"
    ));
}

/// Vite can resolve a deferred literal dynamic import before module evaluation.
#[test]
fn single_conditional_namespace_load_refuses_dynamic_import() {
    assert_conditional_namespace_helper_unproved(include_str!(
        "../../tests/fixtures/conditional-namespace-load/dynamic-import.ts"
    ));
}

/// An unselected arm can still contribute a module-scope binding.
#[test]
fn single_conditional_namespace_load_refuses_hoisted_binding() {
    let root = include_str!("../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let barrel = include_str!("../../fixtures/oracle/conditional-namespace-load/barrel.ts");
    let helper =
        include_str!("../../tests/fixtures/conditional-namespace-load/ssr-hoisted-binding.js");
    let block_scoped = helper.replace("var __vite_ssr_import_0__", "let __vite_ssr_import_0__");
    for (helper, loads) in [(helper, 0), (block_scoped.as_str(), 1)] {
        assert_owned_conditional_namespace_route(
            &[
                ("conditional.test.ts", root),
                ("barrel.ts", barrel),
                ("helper.js", helper),
            ],
            loads,
        );
    }
}

/// SSR can introduce a superclass alias even for a class in an unselected arm.
#[test]
fn single_conditional_namespace_load_refuses_ssr_superclass_alias() {
    let root = include_str!("../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let barrel = include_str!("../../fixtures/oracle/conditional-namespace-load/barrel.ts");
    let helper =
        include_str!("../../tests/fixtures/conditional-namespace-load/ssr-class-binding.js");
    let no_superclass = helper.replace(" extends __vite_ssr_import_0__", "");
    for (helper, loads) in [(helper, 0), (no_superclass.as_str(), 1)] {
        assert_owned_conditional_namespace_route(
            &[
                ("conditional.test.ts", root),
                ("barrel.ts", barrel),
                ("helper.js", helper),
            ],
            loads,
        );
    }
}

/// The same worker can reuse a helper module before a second test file is collected.
#[test]
fn single_conditional_namespace_load_refuses_shared_workers() {
    let root = include_str!("../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let barrel = include_str!("../../fixtures/oracle/conditional-namespace-load/barrel.ts");
    let helper = include_str!("../../fixtures/oracle/conditional-namespace-load/helper.ts");
    let config =
        include_str!("../../tests/fixtures/conditional-namespace-load/nonisolated.config.ts");
    let project = include_str!("../../tests/fixtures/conditional-namespace-load/project.config.ts");
    let workspace = include_str!("../../tests/fixtures/conditional-namespace-load/workspace.json");
    let projects = include_str!("../../tests/fixtures/conditional-namespace-load/projects.ts");
    let callers = ["conditional.test.ts", "second-conditional.test.ts"];
    let config_cases = [
        (None, 1),
        (Some(("vitest.config.ts", config)), 0),
        (Some(("vitest.workspace.json", workspace)), 0),
        (Some(("vitest.projects.json", workspace)), 0),
        (Some(("vitest.projects.ts", projects)), 0),
    ];
    for (config, loads) in config_cases {
        let mut files = vec![
            (callers[0], root),
            (callers[1], root),
            ("barrel.ts", barrel),
            ("helper.ts", helper),
            ("project.config.ts", project),
        ];
        files.extend(config);
        let outcomes = corpora(&files, &callers);
        assert_eq!(outcomes.len(), callers.len());
        for (path, corpus) in callers.into_iter().zip(outcomes) {
            assert_conditional_namespace_corpus(path, corpus, loads);
        }
    }
}

/// Scanning a nested package does not put it in an independently configured worker.
#[test]
fn single_conditional_namespace_load_refuses_parent_worker_config() {
    let root = include_str!("../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let barrel = include_str!("../../fixtures/oracle/conditional-namespace-load/barrel.ts");
    let helper = include_str!("../../fixtures/oracle/conditional-namespace-load/helper.ts");
    let config =
        include_str!("../../tests/fixtures/conditional-namespace-load/nonisolated.config.ts");
    let callers = ["conditional.test.ts", "second-conditional.test.ts"];
    for (config, loads) in [(None, 1), (Some(("vitest.config.ts", config)), 0)] {
        let mut files = vec![
            ("packages/foo/conditional.test.ts", root),
            ("packages/foo/second-conditional.test.ts", root),
            ("packages/foo/barrel.ts", barrel),
            ("packages/foo/helper.ts", helper),
        ];
        files.extend(config);
        let outcomes = runs_under("packages/foo", &files, &[&callers]).remove(0);
        assert_eq!(outcomes.len(), callers.len());
        for (path, corpus) in callers.into_iter().zip(outcomes) {
            assert_conditional_namespace_corpus(path, corpus, loads);
        }
    }
}

/// Untransformed module syntax must be accepted even by Node releases without resource declarations.
#[test]
fn single_conditional_namespace_load_refuses_resource_declarations() {
    let root = include_str!("../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let barrel = include_str!("../../fixtures/oracle/conditional-namespace-load/barrel.ts");
    let helper = include_str!("../../tests/fixtures/conditional-namespace-load/using-resource.mjs");
    for (declaration, loads) in [("const", 1), ("using", 0), ("await using", 0)] {
        let helper = helper.replace("using resource", &format!("{declaration} resource"));
        assert_owned_conditional_namespace_route(
            &[
                ("conditional.test.ts", root),
                ("barrel.ts", barrel),
                ("helper.mjs", helper.as_str()),
            ],
            loads,
        );
    }
}

/// The helper's own transform can fail even though the barrel's import resolves.
#[test]
fn single_conditional_namespace_load_refuses_unresolved_transform_config() {
    let root = include_str!("../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let barrel = include_str!("../../fixtures/oracle/conditional-namespace-load/barrel.ts")
        .replace("'./helper'", "'./src/helper'");
    let helper = include_str!("../../fixtures/oracle/conditional-namespace-load/helper.ts");
    let config =
        include_str!("../../tests/fixtures/conditional-namespace-load/transform-tsconfig.json");
    for (base, loads) in [(Some(("src/base.json", "{}")), 1), (None, 0)] {
        let mut files = vec![
            ("conditional.test.ts", root),
            ("barrel.ts", barrel.as_str()),
            ("src/helper.ts", helper),
            ("src/tsconfig.json", config),
        ];
        files.extend(base);
        assert_owned_conditional_namespace_route(&files, loads);
    }
}

/// A committed catalog follows the transform's own config discovery: a nearer config that owns the
/// file shadows a failed ancestor, and one that does not keeps the ancestor's failure rules. The
/// working tree keeps its strict check and records no load past any failed ancestor.
#[test]
fn single_conditional_namespace_load_follows_the_transform_config_discovery() {
    use crate::lang::Sources;
    let root = include_str!("../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let barrel = include_str!("../../fixtures/oracle/conditional-namespace-load/barrel.ts");
    let helper = include_str!("../../fixtures/oracle/conditional-namespace-load/helper.ts");
    const BROKEN: &str = r#"{"extends":"./missing.json"}"#;
    const ABSENT_PACKAGE: &str = r#"{"extends":"missing-pkg/tsconfig.json"}"#;
    const OWNS: &str = r#"{"include":["./**"]}"#;
    const EXCLUDES: &str = r#"{"exclude":["**/*"]}"#;
    // Ancestor, nearer config, working-tree loads, committed loads, catalog readable, degraded.
    for (ancestor, nearer, working, committed, readable, degraded) in [
        (BROKEN, "{}", 0, Some(1), true, false),
        (ABSENT_PACKAGE, "{}", 0, Some(1), true, false),
        (BROKEN, OWNS, 0, Some(1), true, false),
        ("{}", "{}", 1, Some(1), true, false),
        ("{}", EXCLUDES, 1, Some(1), true, false),
        ("{}", BROKEN, 0, None, false, false),
        ("{}", ABSENT_PACKAGE, 0, None, true, true),
        (BROKEN, EXCLUDES, 0, None, false, false),
        (ABSENT_PACKAGE, EXCLUDES, 0, None, true, true),
    ] {
        let files = [
            ("src/conditional.test.ts", root),
            ("src/barrel.ts", barrel),
            ("src/helper.ts", helper),
            ("src/tsconfig.json", nearer),
            ("tsconfig.json", ancestor),
        ];
        let label = format!("{ancestor} over {nearer}");
        let [corpus] = corpora(&files, &["src/conditional.test.ts"])
            .try_into()
            .unwrap();
        assert_conditional_namespace_corpus("src/conditional.test.ts", corpus, working);
        let dir = crate::modes::tests::repository_with(
            &files
                .iter()
                .map(|(path, text)| (*path, text.as_bytes()))
                .collect::<Vec<_>>(),
        );
        let project = dir.path().canonicalize().unwrap();
        let view =
            std::sync::Arc::new(crate::modes::RevisionFiles::load(&project, "HEAD", None).unwrap());
        let mut engine = Engine::with_sources(Sources::committed(view.clone()));
        let relative = Path::new("src").join("conditional.test.ts");
        let source = fs::read_to_string(project.join(&relative)).unwrap();
        engine.read(
            &project.join(&relative),
            &relative,
            &source,
            Setting::vitest5(&project),
            false,
            Vec::new(),
        );
        assert_eq!(view.ensure_readable().is_ok(), readable, "{label}");
        assert_eq!(view.configuration_degraded(), degraded, "{label}");
        if let Some(loads) = committed {
            assert_eq!(engine.tests, 2 + loads, "{label}");
            assert_eq!(engine.eligible, 2, "{label}");
        }
    }
}

/// The project's configuration is read only where its answer can stand in one. A file whose
/// helpers all stand behind recorded loads withholds nothing, a file that proves no dependency
/// records and reports nothing, and a single provider with no import to select records none, so
/// none of them reads it; none is read until every ancestor has proved free of a workspace file
/// and every governing configuration has proved inside the analysis root and a regular file; and a
/// configuration the framework passes over is never read. In a committed view a read that fails
/// refuses the baseline, so a configuration the view cannot decode refuses none for them and
/// changes no answer. A load that does depend on the configuration still reads it.
#[test]
fn recorded_conditional_loads_read_no_project_configuration() {
    use crate::lang::Sources;
    let helper = include_str!("../../fixtures/oracle/conditional-namespace-load/helper.ts");
    let helper2 = helper.replace("selected helper case", "selected helper2 case");
    let barrel = include_str!("../../fixtures/oracle/conditional-namespace-load/barrel.ts");
    let test_source = |statements: &str| {
        format!(
            "{statements}\n\
             test('conditional namespace left', () => expect(11).toBe(11));\n\
             test('conditional namespace right', () => expect(11).toBe(11));"
        )
    };
    // A configuration the committed view cannot decode: the working tree reads none of it and
    // withholds the load, and a committed view refuses the baseline for reading it.
    let undecodable: &[u8] = b"export default { test: {} } // \xff\n";
    let mut at_limit = b"export default {}\n".to_vec();
    at_limit.resize(
        crate::framework::vitest::config::MAX_CONFIG_SOURCE_BYTES as usize,
        b' ',
    );
    let mut past_limit = at_limit.clone();
    past_limit.push(0xff);
    // The analysis root inside the repository, the test file, its statements, what else the
    // project holds, the loads the working tree records, and whether the committed view stays
    // readable. The mocking namespace is imported only by the file that calls it: an import of it
    // that is never called keeps a file off the namespace route.
    for (analysis_root, test, statements, others, loads, readable) in [
        // Two helpers by direct imports: both loads are recorded, so nothing is withheld.
        (
            "",
            "conditional.test.ts",
            "import { expect, test } from 'vitest';\nimport './helper'\nimport './helper2'",
            vec![
                ("helper.ts", helper.as_bytes()),
                ("helper2.ts", helper2.as_bytes()),
                ("vitest.config.ts", undecodable),
            ],
            2,
            true,
        ),
        // A mock Vitest hoists above the imports: the file proves no dependency.
        (
            "",
            "conditional.test.ts",
            "import { expect, test, vi } from 'vitest';\nvi.mock('./barrel', () => ({}))\n\
             import './barrel'",
            vec![
                ("barrel.ts", barrel.as_bytes()),
                ("helper.ts", helper.as_bytes()),
                ("vitest.config.ts", undecodable),
            ],
            0,
            true,
        ),
        // One helper behind a namespace re-export: whether its load is recorded is the
        // configuration's answer, so it is read.
        (
            "",
            "conditional.test.ts",
            "import { expect, test } from 'vitest';\nimport './barrel'",
            vec![
                ("barrel.ts", barrel.as_bytes()),
                ("helper.ts", helper.as_bytes()),
                ("vitest.config.ts", undecodable),
            ],
            0,
            false,
        ),
        (
            "",
            "conditional.test.ts",
            "import { expect, test } from 'vitest';\nimport './barrel'",
            vec![
                ("barrel.ts", barrel.as_bytes()),
                ("helper.ts", helper.as_bytes()),
                ("vitest.config.ts", at_limit.as_slice()),
            ],
            1,
            true,
        ),
        // A byte beyond the limit cannot cause a committed UTF-8 read failure.
        (
            "",
            "conditional.test.ts",
            "import { expect, test } from 'vitest';\nimport './barrel'",
            vec![
                ("barrel.ts", barrel.as_bytes()),
                ("helper.ts", helper.as_bytes()),
                ("vitest.config.ts", past_limit.as_slice()),
            ],
            0,
            true,
        ),
        // One helper behind a star the file declares: no import selects it, so nothing is
        // recorded whatever the configuration says.
        (
            "",
            "conditional.test.ts",
            "import { expect, test } from 'vitest';\nexport * from './helper'",
            vec![
                ("helper.ts", helper.as_bytes()),
                ("vitest.config.ts", undecodable),
            ],
            0,
            true,
        ),
        // A workspace file withholds the proof by itself: the nearer configuration is not read
        // for a decision the root already made.
        (
            "",
            "tests/conditional.test.ts",
            "import { expect, test } from 'vitest';\nimport '../barrel'",
            vec![
                ("barrel.ts", barrel.as_bytes()),
                ("helper.ts", helper.as_bytes()),
                ("tests/vitest.config.ts", undecodable),
                ("vitest.workspace.ts", b"export default []\n"),
            ],
            0,
            true,
        ),
        // A non-regular ancestor configuration withholds the proof by itself: the nearer
        // configuration is not read for a decision the root already made.
        (
            "",
            "tests/conditional.test.ts",
            "import { expect, test } from 'vitest';\nimport '../barrel'",
            vec![
                ("barrel.ts", barrel.as_bytes()),
                ("helper.ts", helper.as_bytes()),
                ("tests/vitest.config.ts", undecodable),
                ("vitest.config.ts/marker.txt", b"not a file\n"),
            ],
            0,
            true,
        ),
        // A configuration above the analysis root withholds the proof by itself: the nearer
        // configuration inside the root is not read.
        (
            "pkg",
            "pkg/tests/conditional.test.ts",
            "import { expect, test } from 'vitest';\nimport '../barrel'",
            vec![
                ("pkg/barrel.ts", barrel.as_bytes()),
                ("pkg/helper.ts", helper.as_bytes()),
                ("pkg/tests/vitest.config.ts", undecodable),
                ("vitest.config.ts", b"export default {}\n"),
            ],
            0,
            true,
        ),
        // A configuration Vitest passes over is not read: the governing one admits the load.
        (
            "",
            "conditional.test.ts",
            "import { expect, test } from 'vitest';\nimport './barrel'",
            vec![
                ("barrel.ts", barrel.as_bytes()),
                ("helper.ts", helper.as_bytes()),
                ("vitest.config.ts", b"export default {}\n"),
                ("vite.config.ts", undecodable),
            ],
            1,
            true,
        ),
    ] {
        let source = test_source(statements);
        let mut files: Vec<(&str, &[u8])> = vec![(test, source.as_bytes())];
        files.extend(others);
        let dir = crate::modes::tests::repository_with(&files);
        let project = dir.path().canonicalize().unwrap();
        let root = if analysis_root.is_empty() {
            project.clone()
        } else {
            project.join(analysis_root)
        };
        let path = project.join(test);
        let relative = path.strip_prefix(&root).unwrap();
        let mut working = Engine::default();
        working.read(
            &path,
            relative,
            &source,
            Setting::vitest5(&root),
            false,
            Vec::new(),
        );
        assert_eq!(working.tests, 2 + loads, "{statements}");
        assert_eq!(working.eligible, 2, "{statements}");
        let view =
            std::sync::Arc::new(crate::modes::RevisionFiles::load(&project, "HEAD", None).unwrap());
        let mut committed = Engine::with_sources(Sources::committed(view.clone()));
        committed.read(
            &path,
            relative,
            &source,
            Setting::vitest5(&root),
            false,
            Vec::new(),
        );
        assert_eq!(committed.tests, working.tests, "{statements}");
        assert_eq!(committed.eligible, working.eligible, "{statements}");
        let read = view.ensure_readable();
        assert_eq!(read.is_ok(), readable, "{statements}: {read:?}");
        if let Err(error) = read {
            assert!(error.to_string().contains("not valid UTF-8"), "{error}");
        }
    }
}

/// A file can opt into an environment that fails before evaluation, even without a config.
#[test]
fn single_conditional_namespace_load_refuses_environment_directives() {
    let root = include_str!("../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let barrel = include_str!("../../fixtures/oracle/conditional-namespace-load/barrel.ts");
    let helper = include_str!("../../fixtures/oracle/conditional-namespace-load/helper.ts");
    let directive =
        include_str!("../../tests/fixtures/conditional-namespace-load/environment-directive.txt");
    let jest = directive.replace("@vitest-environment", "@jest-environment");
    for (directive, loads) in [("", 1), (directive, 0), (jest.as_str(), 0)] {
        let root = format!("{directive}{root}");
        assert_owned_conditional_namespace_route(
            &[
                ("conditional.test.ts", root.as_str()),
                ("barrel.ts", barrel),
                ("helper.ts", helper),
            ],
            loads,
        );
    }
}

/// An explicit file can resolve without Vitest being able to erase its TypeScript syntax.
#[test]
fn single_conditional_namespace_load_refuses_untransformed_cts() {
    let root = include_str!("../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let barrel = include_str!("../../fixtures/oracle/conditional-namespace-load/barrel.ts");
    let helper = include_str!("../../tests/fixtures/conditional-namespace-load/typed-condition.ts");
    for (file, loads) in [("helper.cts", 0), ("helper.ts", 1)] {
        let barrel = barrel.replace("'./helper'", &format!("'./{file}'"));
        assert_owned_conditional_namespace_route(
            &[
                ("conditional.test.ts", root),
                ("barrel.ts", &barrel),
                (file, helper),
            ],
            loads,
        );
    }
}

/// CommonJS suffixes leave both edges unknown even when the source path is explicit.
#[test]
fn single_conditional_namespace_load_refuses_unresolved_vite_suffixes() {
    let root = include_str!("../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let barrel = include_str!("../../fixtures/oracle/conditional-namespace-load/barrel.ts");
    let helper = include_str!("../../fixtures/oracle/conditional-namespace-load/helper.ts");
    for suffix in ["cts", "cjs"] {
        for (barrel_path, helper_path) in [
            (format!("barrel.{suffix}"), String::from("helper.ts")),
            (String::from("barrel.ts"), format!("helper.{suffix}")),
        ] {
            let explicit_root = root.replace("'./barrel'", &format!("'./{barrel_path}'"));
            let explicit_barrel = barrel.replace("'./helper'", &format!("'./{helper_path}'"));
            for (root, barrel) in [
                (root, barrel),
                (explicit_root.as_str(), explicit_barrel.as_str()),
            ] {
                assert_owned_conditional_namespace_route(
                    &[
                        ("conditional.test.ts", root),
                        (&barrel_path, barrel),
                        (&helper_path, helper),
                    ],
                    0,
                );
            }
        }
    }
}

/// Either ambiguous edge withholds the load, while explicit TypeScript paths still record it.
#[test]
fn single_conditional_namespace_load_refuses_competing_sources() {
    let root = include_str!("../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let barrel = include_str!("../../fixtures/oracle/conditional-namespace-load/barrel.ts");
    let helper = include_str!("../../fixtures/oracle/conditional-namespace-load/helper.ts");
    let inactive =
        include_str!("../../tests/fixtures/conditional-namespace-load/no-registration.js");
    let explicit_root = root.replace("'./barrel'", "'./barrel.ts'");
    let explicit_barrel = barrel.replace("'./helper'", "'./helper.ts'");
    for other in ["barrel.js", "helper.js"] {
        for (root, barrel, loads) in [
            (root, barrel, 0),
            (explicit_root.as_str(), explicit_barrel.as_str(), 1),
        ] {
            assert_owned_conditional_namespace_route(
                &[
                    ("conditional.test.ts", root),
                    ("barrel.ts", barrel),
                    ("helper.ts", helper),
                    (other, inactive),
                ],
                loads,
            );
        }
    }
}

/// Both direct tests survive a helper whose evaluation is unproved.
fn assert_conditional_namespace_helper_unproved(helper: &str) {
    assert_owned_conditional_namespace_route(
        &[
            (
                "conditional.test.ts",
                include_str!(
                    "../../fixtures/oracle/conditional-namespace-load/conditional.test.ts"
                ),
            ),
            (
                "barrel.ts",
                include_str!("../../fixtures/oracle/conditional-namespace-load/barrel.ts"),
            ),
            ("helper.ts", helper),
        ],
        0,
    );
}

/// Each route must extract both direct tests and preserve their duplicate finding.
fn assert_owned_conditional_namespace_route(files: &[(&str, &str)], loads: usize) {
    let [corpus] = corpora(files, &["conditional.test.ts"]).try_into().unwrap();
    assert_conditional_namespace_corpus("conditional.test.ts", corpus, loads);
}

/// Scope fixtures need a scratch parent free from ambient package configuration.
fn config_scope_fixture() -> tempfile::TempDir {
    config_scope_fixture_with(|_| Ok(()))
}

/// Select and prepare an isolation fixture under the platform's temporary parents.
fn config_scope_fixture_with(prepare: impl Fn(&Path) -> std::io::Result<()>) -> tempfile::TempDir {
    #[cfg(unix)]
    let fallback = Some(std::path::PathBuf::from("/tmp"));
    #[cfg(windows)]
    let fallback = std::env::var_os("LOCALAPPDATA")
        .map(|directory| std::path::PathBuf::from(directory).join("Temp"));
    #[cfg(not(any(unix, windows)))]
    let fallback = None;
    config_scope_fixture_under(&std::env::temp_dir(), fallback.as_deref(), prepare)
        .expect("a writable temporary directory for the config scope fixture")
}

/// Use the first writable scratch parent and give the fixture its own transform settings.
fn config_scope_fixture_under(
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

/// Use an eligible configured parent even when the fallback is unavailable.
#[test]
fn config_scope_fixture_prefers_clean_configured_tempdir() {
    let scratch = config_scope_fixture();
    let root = scratch.path().canonicalize().unwrap();
    let preferred = root.join("preferred");
    let fallback = root.join("fallback");
    fs::create_dir(&preferred).unwrap();
    let select = |preferred: &Path, fallback: Option<&Path>| {
        config_scope_fixture_under(preferred, fallback, |_| Ok(()))
    };

    let directory = select(&preferred, None).unwrap();
    assert_eq!(directory.path().parent(), Some(preferred.as_path()));

    fs::write(
        preferred.join("tsconfig.json"),
        r#"{"compilerOptions":{"verbatimModuleSyntax":true}}"#,
    )
    .unwrap();
    let directory = select(&preferred, Some(&preferred)).unwrap();
    assert_eq!(directory.path().parent(), Some(preferred.as_path()));
    assert_eq!(
        fs::read_to_string(directory.path().join("tsconfig.json")).unwrap(),
        "{}"
    );

    fs::create_dir(&fallback).unwrap();
    let directory = select(&root.join("missing"), Some(&fallback)).unwrap();
    assert_eq!(directory.path().parent(), Some(fallback.as_path()));

    let directory = config_scope_fixture_under(&preferred, Some(&fallback), |fixture| {
        if fixture.parent() == Some(preferred.as_path()) {
            return Err(std::io::ErrorKind::Unsupported.into());
        }
        fs::write(fixture.join("prepared"), "")
    })
    .unwrap();
    assert_eq!(directory.path().parent(), Some(fallback.as_path()));
    assert!(directory.path().join("prepared").is_file());

    let package = root.join("package");
    let nested = package.join("scratch");
    fs::create_dir_all(&nested).unwrap();
    for (marker, source) in [
        ("package.json", "{}"),
        ("vite.config.ts", "{}"),
        ("vitest.workspace.json", "{}"),
        ("tsconfig.json", r#"{"extends":"./missing.json"}"#),
    ] {
        let marker = package.join(marker);
        fs::write(&marker, source).unwrap();
        let directory = select(&nested, Some(&fallback)).unwrap();
        assert_eq!(directory.path().parent(), Some(fallback.as_path()));
        assert!(select(&nested, None).is_err());
        fs::remove_file(marker).unwrap();
    }
}

/// Check configuration behavior with the package hierarchy established by the fixture.
fn assert_configured_conditional_namespace_route(files: &[(&str, &str)], loads: usize) {
    let directory = config_scope_fixture();
    let [corpus] = runs_at(directory.path(), "", files, &[&["conditional.test.ts"]])
        .remove(0)
        .try_into()
        .unwrap();
    assert_conditional_namespace_corpus("conditional.test.ts", corpus, loads);
}

/// The exact load count and the independent pair hold for each test file's corpus.
fn assert_conditional_namespace_corpus(path: &str, corpus: FileCorpus, loads: usize) {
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

/// Provider tracking overflow reports its own cause even when each direct import records a load.
#[test]
fn conditional_provider_limit_reports_its_actual_cause() {
    let helper = include_str!("../../fixtures/oracle/conditional-namespace-load/helper.ts");
    let mut sources = Vec::new();
    let imports: Vec<_> = (0..=256)
        .map(|index| {
            sources.push((format!("helper{index}.ts"), helper.to_owned()));
            format!("import './helper{index}';")
        })
        .collect();
    // Read small groups first so the root reuses the provider summaries within its import budget.
    let mut roots = Vec::new();
    for (index, group) in imports.chunks(32).enumerate() {
        let path = format!("warm{index}.test.ts");
        sources.push((path.clone(), conditional_root(&group.join("\n"))));
        roots.push(path);
    }
    for (path, count) in [("at.test.ts", 256), ("past.test.ts", 257)] {
        sources.push((
            path.to_owned(),
            conditional_root(&imports[..count].join("\n")),
        ));
        roots.push(path.to_owned());
    }
    let files: Vec<_> = sources
        .iter()
        .map(|(path, source)| (path.as_str(), source.as_str()))
        .collect();
    let roots: Vec<_> = roots.iter().map(String::as_str).collect();
    let mut corpora = corpora(&files, &roots);
    let past = corpora.pop().unwrap();
    let at = corpora.pop().unwrap();
    assert!(at.context_refusals.is_empty(), "{:?}", at.context_refusals);
    assert_conditional_namespace_corpus("at.test.ts", at, 256);
    assert_eq!(past.context_refusals.len(), 1);
    assert_eq!(
        past.context_refusals[0].reason(),
        Some((
            crate::model::ExclusionReason::HelperExportUnreadable,
            "conditional registration helper tracking exceeded its limit, so the number of registrations that could not be established is unknown",
        ))
    );
    assert_conditional_namespace_corpus("past.test.ts", past, 257);
}

/// A quoted registration export still crosses an ordinary star with either internal spelling.
#[test]
fn single_conditional_namespace_load_retains_quoted_star_bindings() {
    for name in [r"\0selected-load", r"\0selected-namespace-load"] {
        let source = format!(
            r#"import {{ "{name}" as check }} from './barrel'; check('quoted binding', () => {{}});"#
        );
        let helper = format!(r#"export {{ test as "{name}" }} from 'vitest';"#);
        let [corpus] = corpora(
            &[
                ("case.test.ts", &source),
                ("barrel.ts", "export * from './helper';"),
                ("helper.ts", &helper),
            ],
            &["case.test.ts"],
        )
        .try_into()
        .unwrap();
        assert_eq!(corpus.tests.len(), 1, "{name}");
        assert_eq!(corpus.tests[0].title.as_deref(), Some("quoted binding"));
    }
}

/// The oracle's callable aliases reach their invocations and leave the independent pair eligible.
#[test]
fn registration_value_aliases_keep_owned_exclusions_and_positive_findings() {
    let files = [
        (
            "case.test.ts",
            include_str!("../../fixtures/oracle/registration-value-aliases/case.test.ts"),
        ),
        (
            "control.test.ts",
            include_str!("../../fixtures/oracle/registration-value-aliases/control.test.ts"),
        ),
        (
            "values.ts",
            include_str!("../../fixtures/oracle/registration-value-aliases/values.ts"),
        ),
    ];
    assert_owned_registration_values(&files, 4);
}

/// Transport uncertainty without changing independent comparison eligibility or load order.
fn assert_owned_registration_values(files: &[(&str, &str)], wrappers: usize) {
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

/// The oracle's mixed exported value is accounted while an independent duplicate pair survives.
#[test]
fn conditional_registration_keeps_owned_exclusions_and_positive_findings() {
    let files = [
        (
            "case.test.ts",
            include_str!("../../fixtures/oracle/conditional-registration/case.test.ts"),
        ),
        (
            "control.test.ts",
            include_str!("../../fixtures/oracle/conditional-registration/control.test.ts"),
        ),
        (
            "values.ts",
            include_str!("../../fixtures/oracle/conditional-registration/values.ts"),
        ),
        (
            "order.test.ts",
            include_str!("../../fixtures/oracle/conditional-registration/order.test.ts"),
        ),
    ];
    let results = runs(
        &files,
        &[
            &["case.test.ts", "control.test.ts", "order.test.ts"],
            &[
                "order.test.ts",
                "control.test.ts",
                "case.test.ts",
                "order.test.ts",
            ],
        ],
    );
    for batch in &results {
        for corpus in batch {
            assert_eq!(corpus.parse_errors, 0);
            if corpus
                .tests
                .iter()
                .any(|case| case.title.as_deref() == Some("retained left"))
            {
                assert_eq!(corpus.tests.len(), 2);
                assert!(corpus.tests.iter().all(|case| case.exclusion.is_none()));
            } else if corpus
                .tests
                .iter()
                .any(|case| case.title.as_deref() == Some("ordered left"))
            {
                assert_eq!(corpus.tests.len(), 4);
                assert_eq!(
                    corpus.exclusions().get(&Exclusion::RegisteredElsewhere),
                    Some(&2)
                );
                assert_eq!(
                    corpus
                        .tests
                        .iter()
                        .filter(|case| case.exclusion.is_none())
                        .count(),
                    2
                );
            } else {
                assert_unproved_registration_corpus(corpus, 2);
            }
        }
    }
    let outcome = owned_outcome(vec![
        ("case.test.ts", results[0][0].clone()),
        ("control.test.ts", results[0][1].clone()),
        ("order.test.ts", results[0][2].clone()),
    ]);
    assert_eq!(outcome.findings.len(), 2, "{:?}", outcome.findings);
    assert!(outcome
        .findings
        .iter()
        .all(|finding| finding.rule == crate::model::Rule::DuplicateTest));
}

/// Escape uncertainty retains its exact placeholder while ordinary duplicate tests stay comparable.
#[test]
fn escape_roles_keep_final_exclusions_and_positive_findings() {
    for (statement, escaped) in [
        ("api;", true),
        ("api.skip;", true),
        ("typeof api;", false),
        ("const held = api;", false),
        ("export default api;", false),
    ] {
        for controls in [false, true] {
            let source = format!(
                "import {{ test as api, expect }} from 'vitest';\n{statement}\n{}",
                if controls {
                    "api('left', () => { expect(1).toBe(1) });\napi('right', () => { expect(1).toBe(1) });"
                } else {
                    ""
                }
            );
            let result = corpora(&[("case.test.ts", &source)], &["case.test.ts"]).remove(0);
            assert_eq!(result.parse_errors, 0);
            assert_eq!(
                result.tests.len(),
                2 * usize::from(controls) + usize::from(escaped),
                "{source}: {result:?}"
            );
            let uncertain: Vec<_> = result
                .tests
                .iter()
                .filter(|test| test.exclusion == Some(Exclusion::RegisteredElsewhere))
                .collect();
            assert_eq!(uncertain.len(), usize::from(escaped), "{source}");
            if escaped {
                assert_eq!(uncertain[0].span.start, Position { line: 2, column: 1 });
                assert!(uncertain[0].title.is_none());
                assert!(!uncertain[0].trace_complete);
            }
            assert_eq!(
                result
                    .tests
                    .iter()
                    .filter(|test| test.exclusion.is_none())
                    .count(),
                2 * usize::from(controls),
                "{source}"
            );
            let outcome = owned_outcome(vec![("case.test.ts", result)]);
            assert_eq!(
                outcome
                    .findings
                    .iter()
                    .filter(|finding| finding.rule == crate::model::Rule::DuplicateTest)
                    .count(),
                usize::from(controls),
                "{source}: {:?}",
                outcome.findings
            );
        }
    }
}

/// The same owned value-escaping helper source is run by the paired Vitest probe.
#[test]
fn owned_escape_source_keeps_both_refusal_reasons() {
    let source = include_str!("../../fixtures/oracle/hooks-only-reach/escape-callee.test.ts")
        .replace("\r\n", "\n");
    let setup =
        include_str!("../../fixtures/oracle/hooks-only-reach/setup.ts").replace("\r\n", "\n");
    let cases =
        include_str!("../../fixtures/oracle/hooks-only-reach/cases.ts").replace("\r\n", "\n");
    let result = corpora(
        &[
            ("case.test.ts", &source),
            ("setup.ts", &setup),
            ("cases.ts", &cases),
        ],
        &["case.test.ts"],
    )
    .remove(0);
    assert_eq!(result.parse_errors, 0);
    assert_eq!(result.tests.len(), 2);
    assert_eq!(
        result.exclusions().get(&Exclusion::RegisteredElsewhere),
        Some(&1)
    );
    assert_eq!(
        result.exclusions().get(&Exclusion::UnprovedRunner),
        Some(&1)
    );
}

/// Require the requested rule to stay silent while retaining diagnostics on failure.
fn assert_rule_absent(outcome: crate::rules::Outcome, rule: crate::model::Rule) {
    assert!(
        outcome.findings.iter().all(|finding| finding.rule != rule),
        "{:?}",
        outcome.findings
    );
}

/// Read one caller together with its imported factory.
fn factory_corpus(factory: &str, caller: &str) -> FileCorpus {
    corpora(
        &[("case.test.ts", caller), ("factory.ts", factory)],
        &["case.test.ts"],
    )
    .remove(0)
}

/// Assert the writer/read batch refuses its reader while an isolated reader stays eligible.
fn assert_mutation_reader(results: &[FileCorpus]) {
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
fn assert_all_wrappers_refused(results: &[FileCorpus]) {
    assert!(
        results
            .iter()
            .flat_map(|corpus| &corpus.tests)
            .all(|case| case.exclusion == Some(Exclusion::RegisteredElsewhere)),
        "{results:?}"
    );
}

/// Read selected files under one shared project authority.
fn corpora(files: &[(&str, &str)], tests: &[&str]) -> Vec<FileCorpus> {
    runs(files, &[tests]).remove(0)
}

/// The corpus of the test files each of `orders` names, read in that order in a run of its own,
/// all over one project holding `files`.
fn runs(files: &[(&str, &str)], orders: &[&[&str]]) -> Vec<Vec<FileCorpus>> {
    runs_under("", files, orders)
}

/// Read the same corpus with discovery limited to one directory within the project.
fn runs_under(root: &str, files: &[(&str, &str)], orders: &[&[&str]]) -> Vec<Vec<FileCorpus>> {
    let dir = tempfile::tempdir().unwrap();
    runs_at(dir.path(), root, files, orders)
}

/// Populate the owned fixture and read its requested test orders from the selected root.
fn runs_at(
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
fn by_title(source: &str) -> HashMap<String, TestCase> {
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

const HEADER: &str =
    "import { test, describe, beforeEach, aroundEach, expect, vi } from 'vitest'\n";

/// Owned hook-only and rewritten-binding inputs retain their distinct final eligibility.
#[test]
fn inventory_record_controls_keep_owned_binding_eligibility() {
    let closed = include_str!("../../fixtures/oracle/binding-stability/annotated-binding.test.ts");
    let annotated = include_str!("../../fixtures/oracle/binding-stability/annotated-binding.ts");
    let open = include_str!("../../fixtures/oracle/binding-stability/reassigned-hook.test.ts");
    let reassigned = include_str!("../../fixtures/oracle/binding-stability/reassigned-hook.ts");
    let support = include_str!("../../fixtures/oracle/binding-stability/support.ts");
    let cases = corpora(
        &[
            ("closed.test.ts", closed),
            ("annotated-binding.ts", annotated),
            ("open.test.ts", open),
            ("reassigned-hook.ts", reassigned),
            ("support.ts", support),
        ],
        &["closed.test.ts", "open.test.ts"],
    );
    assert_eq!(cases.len(), 2);
    assert_eq!(cases[0].tests.len(), 1);
    // The open input also retains a module-load placeholder through its support import.
    assert_eq!(cases[1].tests.len(), 3);
    assert_eq!(cases[0].tests[0].title.as_deref(), Some("stays comparable"));
    assert_eq!(cases[0].tests[0].exclusion, None);
    assert_eq!(
        cases[1].exclusions().get(&Exclusion::RegisteredElsewhere),
        Some(&2)
    );
    let named: Vec<_> = cases[1]
        .tests
        .iter()
        .filter(|case| case.title.as_deref() == Some("stays comparable"))
        .collect();
    assert_eq!(named.len(), 1);
    assert_eq!(named[0].exclusion, Some(Exclusion::UnprovedRunner));
}

/// A forwarding helper's eager call counts once, including through a namespace re-export.
#[test]
fn forwarding_builder_load_keeps_owned_ordinary_duplicate() {
    let inputs = [
        (
            "builder.ts",
            include_str!("../../fixtures/oracle/stored-builder-forwarding-load/builder.ts"),
        ),
        (
            "helper.ts",
            include_str!("../../fixtures/oracle/stored-builder-forwarding-load/helper.ts"),
        ),
        (
            "pure-helper.ts",
            include_str!("../../fixtures/oracle/stored-builder-forwarding-load/pure-helper.ts"),
        ),
        (
            "load.test.ts",
            include_str!("../../fixtures/oracle/stored-builder-forwarding-load/load.test.ts"),
        ),
        (
            "forward.test.ts",
            include_str!("../../fixtures/oracle/stored-builder-forwarding-load/forward.test.ts"),
        ),
        (
            "pure.test.ts",
            include_str!("../../fixtures/oracle/stored-builder-forwarding-load/pure.test.ts"),
        ),
        (
            "namespace-barrel.ts",
            include_str!("../../fixtures/oracle/stored-builder-forwarding-load/namespace-barrel.ts"),
        ),
        (
            "namespace-bridge.ts",
            include_str!("../../fixtures/oracle/stored-builder-forwarding-load/namespace-bridge.ts"),
        ),
        (
            "classic/bridge.tsx",
            include_str!("../../fixtures/oracle/stored-builder-forwarding-load/classic/bridge.tsx"),
        ),
        (
            "classic/tsconfig.json",
            include_str!("../../fixtures/oracle/stored-builder-forwarding-load/classic/tsconfig.json"),
        ),
        (
            "automatic/bridge.tsx",
            include_str!("../../fixtures/oracle/stored-builder-forwarding-load/automatic/bridge.tsx"),
        ),
        (
            "automatic/tsconfig.json",
            include_str!("../../fixtures/oracle/stored-builder-forwarding-load/automatic/tsconfig.json"),
        ),
        (
            "retained/bridge.ts",
            include_str!(
                "../../fixtures/oracle/stored-builder-forwarding-load/retained/bridge.ts"
            ),
        ),
        (
            "retained/type-forwarder.ts",
            include_str!(
                "../../fixtures/oracle/stored-builder-forwarding-load/retained/type-forwarder.ts"
            ),
        ),
        (
            "retained/tsconfig.json",
            include_str!(
                "../../fixtures/oracle/stored-builder-forwarding-load/retained/tsconfig.json"
            ),
        ),
        (
            "namespace-elided-barrel.ts",
            include_str!(
                "../../fixtures/oracle/stored-builder-forwarding-load/namespace-elided-barrel.ts"
            ),
        ),
        (
            "namespace-erased-type-barrel.ts",
            include_str!(
                "../../fixtures/oracle/stored-builder-forwarding-load/namespace-erased-type-barrel.ts"
            ),
        ),
        (
            "namespace-js-bridge.js",
            include_str!(
                "../../fixtures/oracle/stored-builder-forwarding-load/namespace-js-bridge.js"
            ),
        ),
        (
            "decorated/bridge.ts",
            include_str!("../../fixtures/oracle/stored-builder-forwarding-load/decorated/bridge.ts"),
        ),
        (
            "decorated/tsconfig.json",
            include_str!("../../fixtures/oracle/stored-builder-forwarding-load/decorated/tsconfig.json"),
        ),
        (
            "namespace-pure-barrel.ts",
            include_str!(
                "../../fixtures/oracle/stored-builder-forwarding-load/namespace-pure-barrel.ts"
            ),
        ),
        (
            "namespace-type-barrel.ts",
            include_str!(
                "../../fixtures/oracle/stored-builder-forwarding-load/namespace-type-barrel.ts"
            ),
        ),
        (
            "namespace-load.test.ts",
            include_str!(
                "../../fixtures/oracle/stored-builder-forwarding-load/namespace-load.test.ts"
            ),
        ),
        (
            "namespace-controls.test.ts",
            include_str!(
                "../../fixtures/oracle/stored-builder-forwarding-load/namespace-controls.test.ts"
            ),
        ),
        (
            "initializing-helper.ts",
            include_str!(
                "../../fixtures/oracle/stored-builder-forwarding-load/initializing-helper.ts"
            ),
        ),
        (
            "initializer.test.ts",
            include_str!("../../fixtures/oracle/stored-builder-forwarding-load/initializer.test.ts"),
        ),
        (
            "exported-initializer-helper.ts",
            include_str!(
                "../../fixtures/oracle/stored-builder-forwarding-load/exported-initializer-helper.ts"
            ),
        ),
        (
            "exported-initializer.test.ts",
            include_str!(
                "../../fixtures/oracle/stored-builder-forwarding-load/exported-initializer.test.ts"
            ),
        ),
    ];
    let mut found = corpora(
        &inputs,
        &[
            "load.test.ts",
            "forward.test.ts",
            "pure.test.ts",
            "namespace-load.test.ts",
            "namespace-controls.test.ts",
            "initializer.test.ts",
            "exported-initializer.test.ts",
        ],
    );
    assert_eq!(found.len(), 7);
    let load = found.remove(0);
    assert_eq!(load.tests.len(), 3, "{load:?}");
    assert_eq!(
        load.exclusions().get(&Exclusion::RegisteredElsewhere),
        Some(&1)
    );
    assert!(load
        .sites
        .iter()
        .any(|site| site.kind == "module-load" && site.line == 2));
    let findings = owned_findings("load.test.ts", load).findings;
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(findings[0].rule, crate::model::Rule::DuplicateTest);
    assert_eq!(findings[0].titles, ["retained left", "retained right"]);

    let forward = found.remove(0);
    assert_eq!(forward.tests.len(), 2, "{forward:?}");
    assert_eq!(
        forward.exclusions().get(&Exclusion::RegisteredElsewhere),
        Some(&2)
    );
    assert_eq!(
        forward
            .sites
            .iter()
            .map(|site| (site.kind, site.line))
            .collect::<Vec<_>>(),
        [("module-load", 2), ("wrapper", 3)]
    );

    let pure = found.remove(0);
    assert_eq!(pure.tests.len(), 1, "{pure:?}");
    assert!(pure.exclusions().is_empty());
    assert!(pure.sites.iter().all(|site| site.kind != "module-load"));

    let namespace = found.remove(0);
    assert_eq!(namespace.tests.len(), 3, "{namespace:?}");
    assert_eq!(
        namespace.exclusions().get(&Exclusion::RegisteredElsewhere),
        Some(&1)
    );
    assert_eq!(
        namespace
            .sites
            .iter()
            .map(|site| (site.kind, site.line))
            .collect::<Vec<_>>(),
        [("module-load", 2), ("test", 3), ("test", 4)]
    );
    let findings = owned_findings("namespace-load.test.ts", namespace).findings;
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(findings[0].rule, crate::model::Rule::DuplicateTest);
    assert_eq!(
        findings[0].titles,
        ["namespace retained left", "namespace retained right"]
    );

    let controls = found.remove(0);
    assert_eq!(controls.tests.len(), 1, "{controls:?}");
    assert!(controls.exclusions().is_empty());
    assert_eq!(
        controls
            .sites
            .iter()
            .map(|site| (site.kind, site.line))
            .collect::<Vec<_>>(),
        [("test", 8)]
    );

    for case in found {
        assert_eq!(case.tests.len(), 2, "{case:?}");
        assert_eq!(
            case.exclusions().get(&Exclusion::RegisteredElsewhere),
            Some(&1)
        );
        assert_eq!(
            case.sites
                .iter()
                .map(|site| (site.kind, site.line))
                .collect::<Vec<_>>(),
            [("module-load", 2), ("test", 3)]
        );
    }
}

/// Counts extracted and excluded cases from an owned source before any finding assertion.
fn counted_corpus(source: &str, path: &str, tests: usize, excluded: usize) -> FileCorpus {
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
fn assert_owned_names(source: &str, path: &str, tests: usize, excluded: usize, expected: &[&str]) {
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

/// The same owned source the collection oracle runs: names, rows and scope; empty tests and todos
/// stay excluded from comparison and still collide by name.
#[test]
fn owned_name_collisions_keep_distinct_rows_and_exclusions() {
    assert_owned_names(
        include_str!("../../fixtures/oracle/name-collisions/cases.test.ts"),
        "cases.test.ts",
        18,
        4,
        &[
            "collision",
            "round 1",
            "round 2",
            "object [object Object]",
            "held",
            "empty",
        ],
    );
}

/// Asserts which titled tests share a same-file key.
fn keys(source: &str, equal: &[(&str, &str)], differ: &[(&str, &str)]) {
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

/// Each exclusion comes from one cause, and its one-edit neighbour is compared.
#[test]
fn each_reason_has_one_cause() {
    let tests = by_title(&format!(
        "{HEADER}test('callback', () => {{ expect(1).toBe(1) }})\n\
         test('empty', () => {{}})\n\
         test('no callback')\n\
         test.todo('todo')\n\
         function later() {{ test('inside', () => {{ expect(1).toBe(1) }}) }}\n\
         [1].forEach(() => test('iterated', () => {{ expect(1).toBe(1) }}))\n\
         let shared = 0\n\
         let reset = 0\n\
         beforeEach(() => {{ reset = 0 }})\n\
         test('writer', () => {{ shared = 1; expect(1).toBe(1) }})\n\
         test('reader', () => {{ expect(shared).toBe(0) }})\n\
         test('reset', () => {{ expect(reset).toBe(0) }})\n\
         test('timed empty', () => {{}}, 1000)\n\
         test('options only', {{ retry: 2 }})\n\
         function blank() {{}}\n\
         const reads = () => {{ expect(shared).toBe(0) }}\n\
         test('named empty', blank)\n\
         test('named reader', reads, 1000)\n\
         test('timed', () => {{ expect(1).toBe(1) }}, 1000)\n\
         test('options first', {{ retry: 2 }}, () => {{ expect(1).toBe(1) }})\n\
         import {{ check }} from './check'\n\
         test('imported', check)"
    ));
    let exclusion = |title: &str| tests[title].exclusion;
    assert_eq!(exclusion("callback"), None);
    assert_eq!(exclusion("empty"), Some(Exclusion::EmptyBody));
    assert_eq!(exclusion("no callback"), Some(Exclusion::NoCallback));
    assert_eq!(exclusion("todo"), Some(Exclusion::NoCallback));
    assert_eq!(
        exclusion("inside"),
        Some(Exclusion::RegisteredInsideFunction)
    );
    assert_eq!(
        exclusion("iterated"),
        None,
        "an iteration callback runs while the file loads"
    );
    assert_eq!(exclusion("reader"), Some(Exclusion::OrderDependentState));
    assert_eq!(
        exclusion("writer"),
        None,
        "only the writer reads its own write"
    );
    assert_eq!(
        exclusion("reset"),
        None,
        "a hook that resets is idempotent per test"
    );
    // The callback is the function, wherever a timeout or options put it.
    assert_eq!(exclusion("timed empty"), Some(Exclusion::EmptyBody));
    assert_eq!(exclusion("options only"), Some(Exclusion::NoCallback));
    // A callback passed by name is refused, whatever it is bound to.
    assert_eq!(exclusion("named empty"), Some(Exclusion::NamedCallback));
    assert_eq!(exclusion("named reader"), Some(Exclusion::NamedCallback));
    assert_eq!(exclusion("timed"), None);
    assert_eq!(exclusion("options first"), None);
    assert_eq!(tests["options first"].key, tests["callback"].key);
    assert_eq!(exclusion("imported"), Some(Exclusion::NamedCallback));
}

/// A test refused only for its callback keeps the name the compared path gives; a registration a
/// function places, or a callback a spread may hide, has none.
#[test]
fn callback_exclusions_keep_their_names() {
    let tests = by_title(
        "import { describe, expect, test } from 'vitest'\n\
         describe('suite', () => { test('empty', () => {}); test.todo('todo') })\n\
         test(function titled() { throw Error('never runs') })\n\
         test.each([1])('row %i', () => {})\n\
         test('compared', () => { expect(1).toBe(1) })\n\
         Promise.resolve().then(() => test('deferred'))\n\
         test('spread', ...[])\n",
    );
    assert_eq!(tests.len(), 7, "{:?}", tests.keys());
    let named = |title: &str| {
        let test = &tests[title];
        (
            test.exclusion,
            test.name.as_ref().map(|name| name.join(" > ")),
        )
    };
    let name = |text: &str| Some(text.to_owned());
    assert_eq!(
        named("empty"),
        (Some(Exclusion::EmptyBody), name("suite > empty"))
    );
    assert_eq!(
        named("todo"),
        (Some(Exclusion::NoCallback), name("suite > todo"))
    );
    assert_eq!(
        named("titled"),
        (Some(Exclusion::NoCallback), name("titled"))
    );
    assert_eq!(
        named("row %i#0"),
        (Some(Exclusion::EmptyBody), name("row 1"))
    );
    assert_eq!(named("compared"), (None, name("compared")));
    assert_eq!(named("deferred"), (Some(Exclusion::NoCallback), None));
    assert_eq!(named("spread"), (Some(Exclusion::UnreadableCallback), None));
    // Vitest marks a test with no callback `todo`, written as `.todo` or not; an empty one runs.
    let inert = |title: &str| tests[title].inert;
    assert!(inert("titled") && inert("todo") && inert("deferred"));
    assert!(!inert("empty") && !inert("compared"));
}

/// A test is proved to run only when no chain or option of it or an enclosing suite can skip or
/// todo it; an option read from a value may.
#[test]
fn may_skip_follows_skip_and_todo_through_options_and_suites() {
    let tests = by_title(
        "import { describe, expect, test } from 'vitest';\n\
         const off = true; const skip = true;\n\
         test('bound', { skip: off }, () => { expect(1).toBe(1) });\n\
         test('bound todo', { todo: off }, () => { expect(1).toBe(1) });\n\
         test('shorthand', { skip }, () => { expect(1).toBe(1) });\n\
         test('literal', { skip: true }, () => { expect(1).toBe(1) });\n\
         test('chained', { retry: 1 }, () => { expect(1).toBe(1) });\n\
         test.skip('chain', () => { expect(1).toBe(1) });\n\
         test('runs', { skip: false, todo: false }, () => { expect(1).toBe(1) });\n\
         test('plain', () => { expect(1).toBe(1) });\n\
         describe('pending', { todo: true }, () => { test('in pending', () => { expect(1).toBe(1) }) });\n\
         describe('held', { skip: off }, () => { test('in held', () => { expect(1).toBe(1) }) });\n\
         describe.skip('skipped', () => { describe('inner', () => { test('in skipped', () => { expect(1).toBe(1) }) }) });\n\
         describe('open', { skip: false }, () => { test('in open', () => { expect(1).toBe(1) }) });\n",
    );
    assert_eq!(tests.len(), 12, "{:?}", tests.keys());
    assert!(tests.values().all(|test| test.exclusion.is_none()));
    let may_skip = |title: &str| tests[title].may_skip;
    for title in [
        "bound",
        "bound todo",
        "shorthand",
        "literal",
        "chain",
        "in pending",
        "in held",
        "in skipped",
    ] {
        assert!(may_skip(title), "{title}");
    }
    for title in ["chained", "runs", "plain", "in open"] {
        assert!(!may_skip(title), "{title}");
    }
    // A literal skip or todo is `inert` on the test or any suite around it; one read from a value
    // is not.
    for title in ["literal", "chain", "in pending", "in skipped"] {
        assert!(tests[title].inert, "{title}");
    }
    for title in [
        "bound",
        "bound todo",
        "shorthand",
        "in held",
        "in open",
        "plain",
    ] {
        assert!(!tests[title].inert, "{title}");
    }
}

/// A scoped mock changes dynamic imports at runtime, so no test in its file is comparable.
#[test]
fn non_hoisted_mock_excludes_the_file_but_hoisted_mock_controls_remain_comparable() {
    let scoped = counted_corpus(
        "import { test, expect, vi } from 'vitest';\n\
         test('first', async () => { vi.doMock('./dep', () => ({ value: 1 })); expect(1).toBe(1) });\n\
         test('second', () => { expect(1).toBe(1) });\n",
        "scoped.test.ts",
        2,
        2,
    );
    assert!(scoped
        .tests
        .iter()
        .all(|test| test.exclusion == Some(Exclusion::NonHoistedMock)));
    assert_eq!(scoped.context_refusals, [Exclusion::NonHoistedMock]);

    let hoisted = counted_corpus(
        "import { test, expect, vi } from 'vitest';\n\
         vi.mock('./dep', () => ({ value: 1 }));\n\
         test('first', () => { expect(1).toBe(1) });\n\
         test('second', () => { expect(1).toBe(1) });\n",
        "hoisted.test.ts",
        2,
        0,
    );
    assert!(hoisted.context_refusals.is_empty());
}

/// Context values that need evaluation are visibly refused instead of sharing a made-up context.
#[test]
fn unreadable_mock_factories_and_fixtures_exclude_their_file() {
    let mock = counted_corpus(
        "import { test, vi } from 'vitest'; import { factory } from './factory';\n\
         vi.mock('./dep', factory); test('a', () => {});",
        "mock.test.ts",
        1,
        1,
    );
    assert_eq!(
        mock.tests[0].exclusion,
        Some(Exclusion::UnreadableMockFactory)
    );
    assert_eq!(mock.context_refusals, [Exclusion::UnreadableMockFactory]);

    // The imported module must exist: a missing one could replace `base.extend`.
    let fixture = corpora(
        &[
            (
                "fixture.test.ts",
                "import { test as base } from 'vitest'; import { makeDb } from './db';\n\
                 const test = base.extend({ db: makeDb() }); test('a', () => {});",
            ),
            ("db.ts", "export const makeDb = () => ({});"),
        ],
        &["fixture.test.ts"],
    )
    .remove(0);
    assert_eq!(fixture.tests.len(), 1);
    assert_eq!(
        fixture.tests[0].exclusion,
        Some(Exclusion::UnreadableFixture)
    );
    assert_eq!(fixture.context_refusals, [Exclusion::UnreadableFixture]);
}

/// A title the analyzer cannot resolve cannot safely take part in either name or body comparison.
#[test]
fn dynamic_titles_are_excluded_but_literal_titles_remain_comparable() {
    let dynamic = counted_corpus(
        "import { test, expect } from 'vitest';\n\
         const suffix = Math.random();\n\
         test(`first ${suffix}`, () => { expect(1).toBe(1) });\n\
         test(`second ${suffix}`, () => { expect(1).toBe(1) });\n",
        "dynamic.test.ts",
        2,
        2,
    );
    assert!(dynamic
        .tests
        .iter()
        .all(|test| test.exclusion == Some(Exclusion::UnresolvedTitle)));
    assert!(dynamic.context_refusals.is_empty());

    let literal = counted_corpus(
        "import { test, expect } from 'vitest';\n\
         test('first', () => { expect(1).toBe(1) });\n\
         test('second', () => { expect(1).toBe(1) });\n",
        "literal.test.ts",
        2,
        0,
    );
    assert_eq!(literal.tests[0].key, literal.tests[1].key);
}

/// A wrapper call, a module load and a registration function read as a value each register tests
/// this file does not spell: one excluded case each.
#[test]
fn what_registers_elsewhere_is_one_excluded_case_per_site() {
    let own = "test('own', () => { expect(1).toBe(1) })\n";
    let elsewhere = format!(
        "import {{ test, expect }} from 'vitest'\nimport {{ suite }} from './suite'\n\
         import './loads'\nsuite()\nrun(test)\n{own}"
    );
    let neighbour = format!(
        "import {{ test, expect }} from 'vitest'\nimport {{ quiet }} from './suite'\n\
         import './quiet'\nquiet()\nrun(1)\n{own}"
    );
    let corpora = corpora(
        &[
            (
                "suite.ts",
                "import { test } from 'vitest'\n\
                 export const suite = () => { test('x', () => {}) }\nexport const quiet = () => 1\n",
            ),
            ("loads.ts", "import { test } from 'vitest'\ntest('on load', () => {})\n"),
            ("quiet.ts", "export const value = 1\n"),
            ("a.test.ts", &elsewhere),
            ("b.test.ts", &neighbour),
        ],
        &["a.test.ts", "b.test.ts"],
    );
    let elsewhere = |corpus: &FileCorpus| {
        corpus
            .exclusions()
            .get(&Exclusion::RegisteredElsewhere)
            .copied()
    };
    assert_eq!(elsewhere(&corpora[0]), Some(3));
    assert_eq!(corpora[0].tests.len(), 4);
    assert_eq!(elsewhere(&corpora[1]), None);
    assert_eq!(corpora[1].tests.len(), 1);
}

/// A proved top-level builder call contributes one load case and retains local comparisons.
#[test]
fn inline_exported_builder_records_only_eager_load() {
    let inputs = [
        (
            "load.test.ts",
            include_str!("../../fixtures/oracle/stored-builder-producer-load/load.test.ts"),
        ),
        (
            "pure.test.ts",
            include_str!("../../fixtures/oracle/stored-builder-producer-load/pure.test.ts"),
        ),
        (
            "eager.ts",
            include_str!("../../fixtures/oracle/stored-builder-producer-load/eager.ts"),
        ),
        (
            "deferred.ts",
            include_str!("../../fixtures/oracle/stored-builder-producer-load/deferred.ts"),
        ),
    ];
    let mut found = corpora(&inputs, &["load.test.ts", "pure.test.ts"]);
    let load = found.remove(0);
    assert_eq!(load.tests.len(), 3, "{load:?}");
    assert_eq!(
        load.exclusions().get(&Exclusion::RegisteredElsewhere),
        Some(&1)
    );
    assert!(load
        .sites
        .iter()
        .any(|site| site.kind == "module-load" && site.line == 2));
    let findings = owned_findings("load.test.ts", load).findings;
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(findings[0].rule, crate::model::Rule::DuplicateTest);
    assert_eq!(findings[0].titles, ["retained left", "retained right"]);

    let pure = found.remove(0);
    assert_eq!(pure.tests.len(), 1, "{pure:?}");
    assert!(pure.exclusions().is_empty());
    assert!(pure.sites.iter().all(|site| site.kind != "module-load"));
}

/// Every key of a file is the same whichever files the run read before it.
#[test]
fn keys_do_not_depend_on_the_order_files_are_read() {
    let test_file = |name: &str| {
        format!(
            "import {{ test, expect, beforeEach }} from 'vitest'\n\
             import {{ helper }} from './m'\nimport {{ x }} from './n'\nimport './setup'\n\
             const local = {}1\nbeforeEach(() => {{ helper() }})\n\
             test('{name}', async () => {{ const n = await import('./n'); expect(x() + local + n.x()).toBe(1) }})\n\
             test.each([[1], [2]])('{name} row', (n) => {{ expect(helper(n)).toBe(n) }})\n",
            "!".repeat(240)
        )
    };
    let (a, b) = (test_file("a"), test_file("b"));
    let files = [
        (
            "m.ts",
            "import { x } from './n'\nexport const helper = (n) => x() + n\n",
        ),
        (
            "n.ts",
            "import { helper } from './m'\nexport const x = () => helper(0)\n",
        ),
        ("setup.ts", "globalThis.ready = true\n"),
        ("a.test.ts", a.as_str()),
        ("b.test.ts", b.as_str()),
    ];
    let runs = runs(
        &files,
        &[&["a.test.ts", "b.test.ts"], &["b.test.ts", "a.test.ts"]],
    );
    let keys = |corpora: &[FileCorpus]| -> Vec<Vec<(Option<usize>, u64, u64)>> {
        corpora
            .iter()
            .map(|corpus| {
                corpus
                    .tests
                    .iter()
                    .map(|test| (test.row, test.key, test.module_key))
                    .collect()
            })
            .collect()
    };
    let forward = keys(&runs[0]);
    let mut backward = keys(&runs[1]);
    backward.reverse();
    assert_eq!(forward[0].len(), 3);
    assert_eq!(forward, backward);
}

/// A hook that builds on the previous value makes what reads it depend on test order; one that
/// sets a value does not.
#[test]
fn an_accumulating_hook_makes_its_readers_order_dependent() {
    for (hook, expected) in [
        ("count++", Some(Exclusion::OrderDependentState)),
        ("count += 1", Some(Exclusion::OrderDependentState)),
        ("count = count + 1", Some(Exclusion::OrderDependentState)),
        ("count = 1", None),
        ("other = count + 1", None),
    ] {
        let tests = by_title(&format!(
            "{HEADER}let count = 0\nlet other = 0\n\
             beforeEach(() => {{ {hook} }})\n\
             test('reads', () => {{ expect(count).toBe(1) }})"
        ));
        assert_eq!(tests["reads"].exclusion, expected, "{hook}");
    }
}

/// Every test site is compared or excluded, and each row of a table is a case of its own.
#[test]
fn every_test_site_is_compared_or_excluded_and_rows_are_cases() {
    let corpus = corpora(
        &[(
            "a.test.ts",
            "import { test, describe } from 'vitest'\n\
             describe('s', () => {\n\
               test.each([[1], [2], [3]])('row %s', (n) => { expect(n).toBeTruthy() })\n\
               test('plain', () => { expect(1).toBe(1) })\n\
               test('empty', () => {})\n\
               test.each([[1], [2]])('blank %s', () => {})\n\
             })",
        )],
        &["a.test.ts"],
    )
    .remove(0);
    let rows: Vec<_> = corpus.tests.iter().map(|test| test.row).collect();
    // An excluded table is still a case per row.
    assert_eq!(
        rows,
        [Some(0), Some(1), Some(2), None, None, Some(0), Some(1)]
    );
    assert_eq!(corpus.exclusions().get(&Exclusion::EmptyBody), Some(&3));
    let test_sites = corpus
        .sites
        .iter()
        .filter(|site| site.kind == "test")
        .count();
    assert_eq!(test_sites, 4);
    assert_eq!(corpus.sites[0].kind, "describe");
    assert_eq!((corpus.sites[1].line, corpus.sites[1].column), (3, 27));
    assert_eq!(corpus.sites[1].chain, "each.()");
}

/// A row whose every parameter is bound keys like the test that spells its values.
#[test]
fn a_bound_row_is_the_test_it_spells() {
    keys(
        "test.each([[1], [2]])('row', (n) => { expect(n).toBe(1) })\n\
         test('spelled', () => { expect(1).toBe(1) })\n\
         test.each([[1]])('unbound', (n, ...rest) => { expect(n).toBe(1) })\n\
         test.each([[1]])('timed row', (n) => { expect(n).toBe(1) }, 1000)\n\
         test('timed spelled', () => { expect(1).toBe(1) }, 1000)",
        &[("row#0", "spelled"), ("timed row#0", "timed spelled")],
        &[("row#1", "spelled"), ("unbound#0", "spelled")],
    );
}

/// A suite adds its hooks, statements and modifiers to its tests' keys; how deep it nests adds
/// nothing.
#[test]
fn suite_context_is_what_a_suite_adds_not_how_deep_it_is() {
    keys(
        "describe('one', () => { test('a', () => { expect(x()).toBe(1) }) })\n\
         describe('two', () => { describe('deeper', () => { test('b', () => { expect(x()).toBe(1) }) }) })\n\
         describe('hooked', () => { beforeEach(() => { reset() }); test('c', () => { expect(x()).toBe(1) }) })\n\
         describe('around', () => { aroundEach(async (run) => { await run() }); test('d', () => { expect(x()).toBe(1) }) })\n\
         describe('env', () => { process.env.MODE = 'x'; test('e', () => { expect(x()).toBe(1) }) })\n\
         describe('stub', () => { vi.stubEnv('MODE', 'x'); test('f', () => { expect(x()).toBe(1) }) })\n\
         describe('scoped', () => { test.scoped({ mode: 'x' }); test('g', () => { expect(x()).toBe(1) }) })\n\
         describe('declares', () => { const local = 1; test('h', () => { expect(x()).toBe(1) }) })\n\
         describe.skipIf(ci)('conditional', () => { test('i', () => { expect(x()).toBe(1) }) })\n\
         describe.fails('inverted', () => { test('j', () => { expect(x()).toBe(1) }) })",
        &[("a", "b"), ("a", "h")],
        &[
            ("a", "c"),
            ("a", "d"),
            ("a", "e"),
            ("a", "f"),
            ("a", "g"),
            ("e", "f"),
            ("a", "i"),
            ("a", "j"),
        ],
    );
}

/// Modifiers and options key a test when they change its outcome, not when they only schedule it.
#[test]
fn modifiers_and_options_key_what_changes_the_outcome() {
    keys(
        "test('a', () => { expect(x()).toBe(1) })\n\
         test.skip('b', () => { expect(x()).toBe(1) })\n\
         test('c', { timeout: 10 }, () => { expect(x()).toBe(1) })\n\
         test.fails('d', () => { expect(x()).toBe(1) })\n\
         test('e', { fails: true }, () => { expect(x()).toBe(1) })",
        &[("a", "b"), ("a", "c"), ("d", "e")],
        &[("a", "d")],
    );
}

/// A cross-file key carries what its file runs while loading; a same-file key does not.
#[test]
fn cross_file_keys_carry_what_each_file_does_while_loading() {
    let body = "test('t', () => { expect(data).toBeTruthy() })";
    let plain =
        format!("import {{ test, expect }} from 'vitest'\nimport data from './data.json'\n{body}");
    let mocked = format!("import {{ test, expect, vi }} from 'vitest'\nimport data from './data.json'\nvi.mock('./x')\n{body}");
    // Vitest hoists only `vi.mock` as spelled: through another binding the call runs in place.
    let renamed = format!("import {{ test, expect, vi as tools }} from 'vitest'\nimport data from './data.json'\ntools.mock('./x')\n{body}");
    // The same mock from another folder, loading the same data file: only the target differs.
    let elsewhere = renamed.replace("'./data.json'", "'../one/data.json'");
    let alias = format!("import {{ test, expect, vitest as tools }} from 'vitest'\nimport data from './data.json'\ntools.mock('./x')\n{body}");
    let namespace = format!("import {{ test, expect }} from 'vitest'\nimport * as framework from 'vitest'\nimport data from './data.json'\nframework.vi.mock('./x')\n{body}");
    // Nothing but the setup file differs between directories.
    let setup = "import { test, expect } from 'vitest'\nimport './setup.js'\ntest('t', () => { expect(globalThis.mode).toBe('a') })".to_owned();
    // What a dynamic import loads, likewise.
    let dynamic = "import { test, expect } from 'vitest'\ntest('t', async () => { expect(await import('./data.json')).toBeTruthy() })".to_owned();
    let corpora = corpora(
        &[
            ("one/a.test.ts", &plain),
            ("one/b.test.ts", &plain),
            ("one/c.test.ts", &mocked),
            ("two/a.test.ts", &plain),
            ("one/data.json", "{}"),
            ("two/data.json", "{}"),
            ("one/d.test.ts", &setup),
            ("one/e.test.ts", &setup),
            ("two/d.test.ts", &setup),
            ("one/setup.js", "globalThis.mode = 'a'"),
            ("two/setup.js", "globalThis.mode = 'b'"),
            ("one/f.test.ts", &dynamic),
            ("one/g.test.ts", &dynamic),
            ("two/f.test.ts", &dynamic),
            ("one/m.test.ts", &renamed),
            ("one/n.test.ts", &alias),
            ("one/o.test.ts", &namespace),
            ("two/m.test.ts", &elsewhere),
        ],
        &[
            "one/a.test.ts",
            "one/b.test.ts",
            "one/c.test.ts",
            "two/a.test.ts",
            "one/d.test.ts",
            "one/e.test.ts",
            "two/d.test.ts",
            "one/f.test.ts",
            "one/g.test.ts",
            "two/f.test.ts",
            "one/m.test.ts",
            "one/n.test.ts",
            "one/o.test.ts",
            "two/m.test.ts",
        ],
    );
    let key = |index: usize| corpora[index].tests[0].module_key;
    assert_eq!(key(0), key(1), "equal files importing one data file");
    assert_ne!(key(0), key(2), "a file that mocks differs");
    assert_ne!(key(0), key(3), "the same spelling names another file");
    assert_eq!(key(4), key(5), "one setup file imported for its effects");
    assert_ne!(
        key(4),
        key(6),
        "a setup file of the same spelling is another file"
    );
    assert_eq!(key(7), key(8), "one data file loaded dynamically");
    assert_ne!(
        key(7),
        key(9),
        "a dynamic import of the same spelling is another file"
    );
    assert!(
        corpora[10..]
            .iter()
            .all(|corpus| corpus.tests[0].exclusion.is_none()),
        "a top-level mock run in place is compared"
    );
    assert_eq!(
        key(10),
        key(11),
        "renamed `vi` and `vitest` mock in place alike"
    );
    assert_eq!(key(10), key(12), "a namespace member mocks in place too");
    assert_ne!(key(10), key(2), "`vi.mock` runs before the imports");
    assert_ne!(key(10), key(0), "a renamed mock still mocks");
    assert_ne!(
        key(10),
        key(13),
        "the same mock spelling in another folder targets another file"
    );
    assert_eq!(
        corpora[0].tests[0].key, corpora[2].tests[0].key,
        "same-file keys ignore module effects"
    );
}

/// A file the parser refuses is an error for the caller, not an empty corpus.
#[test]
fn refusals_reach_the_caller() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.test.ts");
    let setting = Setting::vitest5(dir.path());
    assert_eq!(
        file(&path, "(((", setting, &mut Run::default()).err(),
        Some(crate::lang::Refusal::Fatal)
    );
}

/// State every test starts from the same value of is not order dependent.
#[test]
fn state_every_test_starts_from_the_same_value_of_is_not_order_dependent() {
    let case = |setup: &str, reader: &str| {
        let tests = by_title(&format!(
            "{HEADER}import {{ beforeAll }} from 'vitest'\n\
             let wrapper = null\n\
             {setup}\n\
             test('writer', () => {{ wrapper = mount(); expect(wrapper).toBeTruthy() }})\n\
             describe('readers', () => {{ test('reader', () => {{ {reader} }}) }})"
        ));
        tests["reader"].exclusion
    };
    let reads = "expect(wrapper).toBeTruthy()";
    let order = Some(Exclusion::OrderDependentState);
    // A before-each reset around the reader, at module level or in its suite.
    assert_eq!(case("beforeEach(() => { wrapper = mount() })", reads), None);
    assert_eq!(
        case(
            "aroundEach(async (run) => { wrapper = mount(); await run() })",
            reads
        ),
        None
    );
    // Not a reset: it runs once, it reads what it replaces, or it is in another suite.
    assert_eq!(case("beforeAll(() => { wrapper = mount() })", reads), order);
    assert_eq!(
        case("beforeEach(() => { wrapper = wrapper || mount() })", reads),
        order
    );
    // A read inside a function the value holds runs later, on the new value.
    assert_eq!(
        case(
            "beforeEach(() => { wrapper = { get: () => wrapper } })",
            reads
        ),
        None
    );
    assert_eq!(
        case(
            "describe('other', () => { beforeEach(() => { wrapper = mount() }) })",
            reads
        ),
        order
    );
    // Nor one that may not run: under a condition, or after a way out of the hook.
    assert_eq!(
        case("beforeEach(() => { if (ready) wrapper = mount() })", reads),
        order
    );
    assert_eq!(
        case(
            "beforeEach(() => { if (ready) return; wrapper = mount() })",
            reads
        ),
        order
    );
    // Nor one a helper registers for whichever suite calls it.
    assert_eq!(
        case(
            "function setup() { beforeEach(() => { wrapper = mount() }) }",
            reads
        ),
        order
    );
    // A concise hook body runs whenever the hook does.
    assert_eq!(case("beforeEach(() => (wrapper = mount()))", reads), None);
    // The reader's own assignment first, directly in its body.
    assert_eq!(
        case("", "wrapper = mount(); expect(wrapper).toBeTruthy()"),
        None
    );
    assert_eq!(
        case("", "expect(wrapper).toBeNull(); wrapper = mount()"),
        order
    );
    assert_eq!(
        case(
            "",
            "if (flag) wrapper = mount(); expect(wrapper).toBeTruthy()"
        ),
        order
    );
}

/// What a file runs while it loads is part of a cross-file key whatever statement holds it: a
/// block or a declaration that calls; a declaration that runs nothing is not.
#[test]
fn every_statement_that_runs_while_the_file_loads_is_module_context() {
    let file = |setup: &str| {
        format!(
            "import {{ test, expect, vi }} from 'vitest'\n{setup}\n\
             test('mode', () => {{ expect(process.env.MODE).toBe('a') }})\n"
        )
    };
    let pairs = [
        (
            "if (true) { vi.stubEnv('MODE', 'a') }",
            "if (true) { vi.stubEnv('MODE', 'b') }",
            false,
        ),
        (
            "if (true) { vi.stubEnv('MODE', 'a') }",
            "if (true) { vi.stubEnv('MODE', 'a') }",
            true,
        ),
        (
            "const env = vi.stubEnv('MODE', 'a')",
            "const env = vi.stubEnv('MODE', 'b')",
            false,
        ),
        ("const unused = 1", "const unused = 2", true),
        (
            "export const env = vi.stubEnv('MODE', 'a')",
            "export const env = vi.stubEnv('MODE', 'b')",
            false,
        ),
        ("export const unused = 1", "export const unused = 2", true),
    ];
    for (left, right, equal) in pairs {
        let (left_file, right_file) = (file(left), file(right));
        let corpora = corpora(
            &[("a.test.ts", &left_file), ("b.test.ts", &right_file)],
            &["a.test.ts", "b.test.ts"],
        );
        let key = |index: usize| corpora[index].tests[0].module_key;
        assert_eq!(key(0) == key(1), equal, "{left} / {right}");
    }
}

/// A test or hook callback passed by name runs at test time: what it writes makes readers order
/// dependent, as an inline one does.
#[test]
fn a_named_callback_writes_at_run_time() {
    let tests = |writer: &str, registration: &str| {
        by_title(&format!(
            "{HEADER}let count = 0\nlet other = 0\nfunction writer() {{ {writer} }}\n\
             test('first', () => {{ expect(count).toBe(0) }})\n{registration}\n\
             test('second', () => {{ expect(count).toBe(0) }})"
        ))
    };
    for registration in ["test('writer', writer)", "beforeEach(writer)"] {
        let writes = tests("count++", registration);
        assert_eq!(
            writes["second"].exclusion,
            Some(Exclusion::OrderDependentState),
            "{registration}"
        );
        let elsewhere = tests("other++", registration);
        assert_eq!(elsewhere["second"].exclusion, None, "{registration}");
    }
}

/// A function in the title position is the title: the callback comes after it.
#[test]
fn a_function_title_is_not_the_callback() {
    let source = format!(
        "{HEADER}const handler = () => {{ expect(1).toBe(1) }}\n\
         test(function title() {{}}, handler)\n\
         test(function title() {{}}, () => {{ expect(1).toBe(1) }})"
    );
    let corpus = corpora(&[("a.test.ts", &source)], &["a.test.ts"]).remove(0);
    let exclusions: Vec<_> = corpus.tests.iter().map(|test| test.exclusion).collect();
    assert_eq!(exclusions, [Some(Exclusion::NamedCallback), None]);
}

/// A callback passed by name is refused however it is bound: reassigned, or shared by two tests.
/// What it writes is still seen, in any argument position, and a named suite body is no suite.
#[test]
fn named_callbacks_are_refused_and_their_writes_seen() {
    let tests = by_title(&format!(
        "{HEADER}function body() {{}}\nbody = () => {{ expect(1).toBe(1) }}\n\
         test('reassigned', body)\n\
         let n = 0\nfunction shared() {{ expect(n++).toBe(0) }}\n\
         test('shared a', shared)\ntest('shared b', shared)\n\
         const timeout = 1000\nlet count = 0\nfunction writer() {{ count++ }}\n\
         test('first', () => {{ expect(count).toBe(0) }})\n\
         test('writer', writer, timeout)\n\
         test('second', () => {{ expect(count).toBe(0) }})\n\
         let state = 0\n\
         function suite() {{ beforeEach(() => {{ state = 0 }}); test('inner', () => {{ expect(state).toBe(0) }}) }}\n\
         describe('s', suite)"
    ));
    let exclusion = |title: &str| tests[title].exclusion;
    for title in ["reassigned", "shared a", "shared b", "writer"] {
        assert_eq!(exclusion(title), Some(Exclusion::NamedCallback), "{title}");
    }
    assert_eq!(exclusion("second"), Some(Exclusion::OrderDependentState));
    assert_eq!(
        exclusion("inner"),
        Some(Exclusion::RegisteredInsideFunction)
    );
}

/// A suite's options are part of its tests' keys when they change the outcome.
#[test]
fn suite_options_key_their_tests() {
    keys(
        "describe('a', { fails: true }, () => { test('expected to fail', () => { expect(1).toBe(1) }) })\n\
         describe('b', () => { test('plain', () => { expect(1).toBe(1) }) })\n\
         describe('c', { timeout: 10 }, () => { test('timed', () => { expect(1).toBe(1) }) })",
        &[("plain", "timed")],
        &[("expected to fail", "plain")],
    );
}

/// An enclosing suite that is expected to fail inverts its tests' outcome; a whole row that cannot
/// be bound is keyed by its cells as written.
#[test]
fn an_expected_failure_suite_and_unbound_rows_key_their_tests() {
    keys(
        "describe.fails('f', () => { test('in fails', () => { expect(1).toBe(1) }) })\n\
         describe('p', () => { test('in plain', () => { expect(1).toBe(1) }) })\n\
         const base = {}\n\
         test.for([{ __proto__: base, n: 1 }, { __proto__: base, n: 2 }, { __proto__: base, n: 1 }])\
         ('proto', ({ n }) => { expect(n).toBe(1) })",
        &[("proto#0", "proto#2")],
        &[("in fails", "in plain"), ("proto#0", "proto#1")],
    );
}

/// A statement that does more than register is context: setup sequenced with a registration counts.
#[test]
fn setup_sequenced_with_a_registration_is_module_context() {
    let file = |mode: &str| {
        format!(
            "import {{ test, expect }} from 'vitest'\n\
             ;(globalThis.mode = '{mode}', test('mode', () => {{ expect(globalThis.mode).toBe('a') }}))\n"
        )
    };
    let (a, b, c) = (file("a"), file("b"), file("a"));
    let corpora = corpora(
        &[("a.test.ts", &a), ("b.test.ts", &b), ("c.test.ts", &c)],
        &["a.test.ts", "b.test.ts", "c.test.ts"],
    );
    let key = |index: usize| corpora[index].tests[0].module_key;
    assert_ne!(key(0), key(1));
    assert_eq!(key(0), key(2));
}

/// A suite body passed by name runs while the file registers: what it writes is part of what the
/// bindings it writes are, not a test's write.
#[test]
fn a_named_suite_body_writes_at_registration_time() {
    keys(
        "const a = { value: 0 }\nconst b = { value: 0 }\n\
         function setup() { a.value = 1 }\ndescribe('s', setup)\n\
         test('reads a', () => { expect(a.value).toBe(0) })\n\
         test('reads b', () => { expect(b.value).toBe(0) })",
        &[],
        &[("reads a", "reads b")],
    );
}

/// The engine reads a file into one excluded-file entry: unresolved reasons with counts, parse
/// errors as a partial read, refusals as unparsed, and sites only when asked for.
#[test]
fn the_engine_reports_each_file_once() {
    let dir = tempfile::tempdir().unwrap();
    let setting = Setting::vitest5(dir.path());
    let mut engine = Engine::default();
    let mut read = |name: &str, source: &str, keep_sites| {
        let path = dir.path().join(name);
        fs::write(&path, source).unwrap();
        engine.read(
            &path,
            name.as_ref(),
            source,
            setting,
            keep_sites,
            Vec::new(),
        )
    };
    let (entry, partial) = read(
        "a.test.ts",
        "import { test, expect } from 'vitest';
function check() { expect(1).toBe(1); }
test('named', check);
test('empty', () => {});
test('kept', () => { expect(1).toBe(1); });
",
        true,
    );
    let entry = entry.unwrap();
    assert_eq!(entry.reason, ExclusionReason::NamedCallback);
    assert_eq!((entry.tests_excluded, entry.tests_total), (1, 3));
    assert!(!partial);
    let (entry, partial) = read(
        "b.test.ts",
        "import { test } from 'vitest';\nx = a ?? b || c;\ntest('e', () => {});\n",
        false,
    );
    assert_eq!(entry.unwrap().reason, ExclusionReason::ParseError);
    assert!(partial);
    let (entry, partial) = read("c.test.txt", "test('t', () => {});\n", true);
    assert_eq!(entry.unwrap().reason, ExclusionReason::UnsupportedSource);
    assert!(partial);
    let (entry, partial) = read(
        "d.test.ts",
        "import { test } from 'vitest';\ntest('e', () => {});\n",
        true,
    );
    assert!(entry.is_none());
    assert!(!partial);
    let deep = format!("x = {}1{};\n", "[".repeat(300), "]".repeat(300));
    let (entry, _) = read("f.test.ts", &deep, false);
    assert_eq!(entry.unwrap().reason, ExclusionReason::SourceLimit);
    // An unterminated file is refused, not read in part.
    let (entry, _) = read("e.test.ts", "test('t', () => {\n", false);
    assert_eq!(entry.unwrap().reason, ExclusionReason::ParseError);
    assert_eq!((engine.tests, engine.unresolved), (5, 1));
    let sites: Vec<_> = engine
        .sites
        .iter()
        .map(|(path, site)| (path.to_str().unwrap(), site.line))
        .collect();
    assert_eq!(
        sites,
        [
            ("a.test.ts", 3),
            ("a.test.ts", 4),
            ("a.test.ts", 5),
            ("d.test.ts", 2)
        ]
    );
    assert!(engine.blind_files().is_empty());
}

/// A file whose every test is unresolved is blind; the files are listed most tests first.
#[test]
fn the_engine_lists_blind_files_most_tests_first() {
    let dir = tempfile::tempdir().unwrap();
    let setting = Setting::vitest5(dir.path());
    let mut engine = Engine::default();
    for (name, count) in [("a.test.ts", 1), ("b.test.ts", 2)] {
        let source = format!(
            "import {{ test, expect }} from 'vitest';\nfunction check() {{ expect(1).toBe(1); }}\n{}",
            "test('named', check);\n".repeat(count)
        );
        let path = dir.path().join(name);
        engine.read(&path, name.as_ref(), &source, setting, false, Vec::new());
    }
    let blind: Vec<_> = engine
        .blind_files()
        .into_iter()
        .map(|file| (file.path.to_str().unwrap().to_owned(), file.tests))
        .collect();
    assert_eq!(
        blind,
        [("b.test.ts".to_owned(), 2), ("a.test.ts".to_owned(), 1)]
    );
}

/// An incomplete trace is listed behind any real cause, and excludes no test from the run.
#[test]
fn an_incomplete_trace_is_listed_last_and_excludes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let setting = Setting::vitest5(dir.path());
    let source = "import { test, expect } from 'vitest';\n\
                  test('t', () => { if (x()) { expect(1).toBe(1); } });\n";
    let path = dir.path().join("a.test.ts");
    let read = |further| {
        let mut engine = Engine::default();
        let (entry, partial) =
            engine.read(&path, "a.test.ts".as_ref(), source, setting, false, further);
        assert!(!partial);
        assert_eq!(engine.unresolved, 0);
        entry.unwrap()
    };
    let alone = read(Vec::new());
    assert_eq!(alone.reason, ExclusionReason::IncompleteTrace);
    assert_eq!(alone.tests_excluded, 0);
    let real = (ExclusionReason::GlobalsUndetermined, "unknown".to_owned());
    let behind = read(vec![real]);
    assert_eq!(behind.reason, ExclusionReason::GlobalsUndetermined);
    assert_eq!(behind.other_reasons, [ExclusionReason::IncompleteTrace]);
}

/// A recovered panic excludes its file and drops the run's caches, which it may have left
/// half-written; a thread that could not start excludes its file and keeps them.
#[test]
fn a_recovered_panic_drops_the_run_caches() {
    let dir = tempfile::tempdir().unwrap();
    let setting = Setting::vitest5(dir.path());
    let fresh = format!("{:?}", Run::default());
    let mut engine = Engine::default();
    fs::write(dir.path().join("b.ts"), "export const b = 1;\n").unwrap();
    let source = "import { test, expect } from 'vitest';\nimport { b } from './b';\ntest('t', () => { expect(b).toBe(1); });\n";
    let path = dir.path().join("a.test.ts");
    engine.read(
        &path,
        "a.test.ts".as_ref(),
        source,
        setting,
        false,
        Vec::new(),
    );
    assert_ne!(format!("{:?}", engine.run), fresh);
    // A thread that never started touched nothing: the caches stay.
    let (entry, partial) = engine.record(RecordRead {
        relative: "s.test.ts".as_ref(),
        read: Err(Failure::Start("refused".to_owned())),
        keep_sites: false,
        further: Vec::new(),
        confined: false,
        limit: None,
    });
    let entry = entry.unwrap();
    assert_eq!(entry.reason, ExclusionReason::ExtractionFailed);
    assert!(entry.detail.contains("could not start"), "{}", entry.detail);
    assert!(partial);
    assert_ne!(format!("{:?}", engine.run), fresh);
    let (entry, partial) = engine.record(RecordRead {
        relative: "p.test.ts".as_ref(),
        read: Err(Failure::Panicked),
        keep_sites: false,
        further: Vec::new(),
        confined: false,
        limit: None,
    });
    assert_eq!(entry.unwrap().reason, ExclusionReason::ExtractionFailed);
    assert!(partial);
    assert_eq!(format!("{:?}", engine.run), fresh);
}

/// A call of a helper that registers only hooks is no excluded case: it registers no test, and
/// its hooks key the tests of its scope. One edit away, a test in the helper makes the call one
/// `registered-elsewhere` case.
#[test]
fn a_hooks_only_helper_call_is_context_not_an_excluded_test() {
    let server = |extra: &str| {
        format!(
            "import {{ afterEach, beforeEach, test }} from 'vitest'\n\
             export function setupServer() {{ beforeEach(() => {{}}); afterEach(() => {{}}); {extra} }}\n"
        )
    };
    let main = "import { describe, expect, test } from 'vitest'
import { setupServer } from './server'
describe('with', () => {
  setupServer()
  test('t', () => { expect(1).toBe(1) })
})
describe('without', () => {
  test('t', () => { expect(1).toBe(1) })
})
";
    let hooks_only = server("");
    let corpus = corpora(
        &[("server.ts", &hooks_only), ("a.test.ts", main)],
        &["a.test.ts"],
    )
    .remove(0);
    assert_eq!(corpus.tests.len(), 2, "{:?}", corpus.tests);
    assert!(corpus.tests.iter().all(|test| test.exclusion.is_none()));
    assert_ne!(
        corpus.tests[0].key, corpus.tests[1].key,
        "the helper's hooks key its scope"
    );
    assert!(corpus.sites.iter().any(|site| site.kind == "hook-wrapper"));
    let registers = server("test('inside', () => {})");
    let corpus = corpora(
        &[("server.ts", &registers), ("a.test.ts", main)],
        &["a.test.ts"],
    )
    .remove(0);
    assert_eq!(
        corpus.exclusions().get(&Exclusion::RegisteredElsewhere),
        Some(&1),
        "{:?}",
        corpus.tests
    );
}

/// A static returned-object leaf and an independent proved helper expand in one atomic batch.
#[test]
fn an_inert_factory_result_can_coexist_with_a_proved_helper() {
    let runner = include_str!("../../fixtures/oracle/factory-result-binding/runner.ts");
    let factory = include_str!("../../fixtures/oracle/factory-result-binding/factory.ts");
    for (path, source) in [
        (
            "direct.test.ts",
            include_str!("../../fixtures/oracle/factory-result-binding/direct.test.ts"),
        ),
        (
            "destructured.test.ts",
            include_str!("../../fixtures/oracle/factory-result-binding/destructured.test.ts"),
        ),
    ] {
        let corpus = corpora(
            &[
                (path, source),
                ("factory.ts", factory),
                ("runner.ts", runner),
            ],
            &[path],
        )
        .remove(0);
        assert_eq!(corpus.tests.len(), 2, "{path}: {:?}", corpus.tests);
        assert!(
            corpus.tests.iter().all(|case| case.exclusion.is_none()),
            "{path}: {:?}",
            corpus.tests
        );
    }

    let source = "import {make} from './factory';import {run} from './runner';\
        run();const result=make('shared');result.cases.nested.read(1)";
    let ordered = corpora(
        &[
            ("ordered.test.ts", source),
            ("factory.ts", factory),
            ("runner.ts", runner),
        ],
        &["ordered.test.ts"],
    )
    .remove(0);
    assert_eq!(
        ordered
            .tests
            .iter()
            .map(|case| case.title.as_deref())
            .collect::<Vec<_>>(),
        [Some("inside"), Some("shared 1")],
        "{:?}",
        ordered.tests
    );

    let unused_object = corpora(
        &[
            (
                "unused-object.test.ts",
                "import {make} from './factory';const r=make();r.cases.read()",
            ),
            (
                "factory.ts",
                "import {test,expect} from 'vitest';export function make(){const defaults={timeout:5};\
                 return {cases:{read:()=>test('unused object',()=>expect(1).toBe(1))}}}",
            ),
        ],
        &["unused-object.test.ts"],
    )
    .remove(0);
    assert_eq!(unused_object.tests.len(), 1, "{:?}", unused_object.tests);
    assert_eq!(
        unused_object.tests[0].exclusion, None,
        "{:?}",
        unused_object.tests
    );

    let derived_factory = "import {test} from 'vitest';export function make({enabled=true}){\
        const identity=fn=>fn;const conditional=fn=>fn.runIf(enabled);return {cases:{\
        plain:value=>identity(test)('plain',()=>value),\
        conditional:value=>conditional(test)('conditional',()=>value)}}}";
    let derived_caller = "import {make} from './factory';const {cases}=make({});\
        cases.plain(1);cases.conditional(1)";
    let derived = corpora(
        &[
            ("derived.test.ts", derived_caller),
            ("factory.ts", derived_factory),
        ],
        &["derived.test.ts"],
    )
    .remove(0);
    assert_eq!(derived.tests.len(), 2, "{:?}", derived.tests);
    assert!(
        derived.tests.iter().all(|case| case.exclusion.is_none()),
        "{:?}",
        derived.tests
    );
    assert_ne!(derived.tests[0].key, derived.tests[1].key);

    let imported_transform = corpora(
        &[
            (
                "imported.test.ts",
                "import {make} from './factory';const result=make();result.cases.read(1)",
            ),
            (
                "factory.ts",
                "import {test} from 'vitest';import {only} from './only';export function make(){\
                 const r=only;return {cases:{read:value=>r(test)('imported',()=>value)}}}",
            ),
            ("only.ts", "export function only(fn){return fn.runIf(true)}"),
        ],
        &["imported.test.ts"],
    )
    .remove(0);
    assert_eq!(
        imported_transform.tests.len(),
        1,
        "{:?}",
        imported_transform.tests
    );
    assert!(
        imported_transform.tests[0].exclusion.is_none(),
        "{:?}",
        imported_transform.tests
    );

    let imported_data = corpora(
        &[
            (
                "data.test.ts",
                "import {make} from './factory';const result=make();result.cases.read()",
            ),
            (
                "factory.ts",
                "import {test,expect} from 'vitest';import {data} from './data';export function make(){\
                 const captured=data;return {cases:{read:()=>test('data',()=>expect(captured).toBe(1))}}}",
            ),
            ("data.ts", "export const data=1"),
        ],
        &["data.test.ts"],
    )
    .remove(0);
    assert!(
        imported_data
            .tests
            .iter()
            .any(|case| case.exclusion == Some(Exclusion::RegisteredElsewhere)),
        "{:?}",
        imported_data.tests
    );

    let uncertain_transform = corpora(
        &[
            (
                "uncertain.test.ts",
                "import {make} from './factory';const result=make();result.cases.read(1)",
            ),
            (
                "factory.ts",
                "import {test} from 'vitest';import {only} from './only';export function make(){\
                 const r=flag?only:fn=>fn;return {cases:{read:value=>r(test)('uncertain',()=>value)}}}",
            ),
            ("only.ts", "export function only(fn){return fn.runIf(true)}"),
        ],
        &["uncertain.test.ts"],
    )
    .remove(0);
    assert!(
        uncertain_transform
            .tests
            .iter()
            .any(|case| case.exclusion == Some(Exclusion::RegisteredElsewhere)),
        "{:?}",
        uncertain_transform.tests
    );

    let caller = |binding: &str| {
        format!("import {{make}} from './factory';import {{run}} from './runner';{binding};run();")
    };
    for (factory, binding) in [
        (
            "export function make(){effect();return {cases:{}}}",
            "const cases=make()",
        ),
        (
            "export function make(flag){if(flag)return {cases:{}};return {cases:{}}}",
            "const cases=make(true)",
        ),
        (
            "export function make(){return {...other}}",
            "const cases=make()",
        ),
        (
            "export function make(){return {cases:{run(){}}}}",
            "const cases=make();cases[key]()",
        ),
    ] {
        let source = caller(binding);
        let corpus = corpora(
            &[
                ("a.test.ts", &source),
                ("factory.ts", factory),
                ("runner.ts", runner),
            ],
            &["a.test.ts"],
        )
        .remove(0);
        assert!(
            corpus
                .tests
                .iter()
                .any(|case| case.exclusion == Some(Exclusion::RegisteredElsewhere)),
            "{binding}: {:?}",
            corpus.tests
        );
    }
}

/// Factory and leaf frames both participate in the final comparison outcome.
#[test]
fn returned_closure_frames_preserve_equivalence_and_conflicts() {
    let factory = include_str!("../../fixtures/oracle/factory-result-binding/factory.ts");
    let callers = [
        (
            "same-a.test.ts",
            "import {make} from './factory';const r=make('same');r.cases.nested.read(1)",
        ),
        (
            "same-b.test.ts",
            "import {make} from './factory';const r=make('same');r.cases.nested.read(1)",
        ),
        (
            "factory-diff.test.ts",
            "import {make} from './factory';const r=make('other');r.cases.nested.read(1)",
        ),
        (
            "leaf-diff.test.ts",
            "import {make} from './factory';const r=make('same');r.cases.nested.read(2)",
        ),
    ];
    let mut files = callers.to_vec();
    files.push(("factory.ts", factory));
    let paths: Vec<_> = callers.iter().map(|(path, _)| *path).collect();
    let corpora = corpora(&files, &paths);
    let keys: Vec<_> = corpora
        .iter()
        .map(|corpus| {
            assert_eq!(corpus.tests.len(), 1, "{:?}", corpus.tests);
            assert!(corpus.tests[0].exclusion.is_none(), "{:?}", corpus.tests);
            corpus.tests[0].key
        })
        .collect();
    assert_eq!(keys[0], keys[1]);
    assert_ne!(keys[0], keys[2]);
    assert_ne!(keys[0], keys[3]);
}

/// Invocation substitution refuses runtime identity and array-hole distinctions JSON erases.
#[test]
fn invocation_frames_refuse_erased_reference_semantics() {
    for (name, helper, first, second) in [
        (
            "identity",
            "import {test,expect} from 'vitest';function inner(x,y,title){test(title,()=>expect(x===y).toBe(true))}\
             export function same(a){inner(a,a,'same')}export function distinct(a){inner(a,{},'distinct')}",
            "import {same} from './helper';same({})",
            "import {distinct} from './helper';distinct({})",
        ),
        (
            "holes",
            "import {test,expect} from 'vitest';export function run(a,title){test(title,()=>expect(a[0]).toBe(null))}",
            "import {run} from './helper';run([,],'hole')",
            "import {run} from './helper';run([null],'null')",
        ),
    ] {
        let paths = [format!("{name}-a.test.ts"), format!("{name}-b.test.ts")];
        let files = [
            (paths[0].as_str(), first),
            (paths[1].as_str(), second),
            ("helper.ts", helper),
        ];
        let corpora = corpora(&files, &[paths[0].as_str(), paths[1].as_str()]);
        assert_eq!(
            corpora.iter().map(|corpus| corpus.tests.len()).sum::<usize>(),
            2,
            "{name}: {corpora:?}"
        );
        let outcome = owned_outcome(
            paths
                .iter()
                .zip(corpora)
                .map(|(path, corpus)| (path.as_str(), corpus))
                .collect(),
        );
        assert!(
            outcome
                .findings
                .iter()
                .all(|finding| finding.rule != crate::model::Rule::CrossFileDuplicate),
            "{name}: {:?}",
            outcome.findings
        );
    }
}

/// Returned factories refuse defaults and transforms whose actual JavaScript result is unmodeled.
#[test]
fn returned_factories_refuse_inherited_defaults_and_async_transforms() {
    let inherited_factory =
        "import {test,expect} from 'vitest';export function make({constructor=1}){\
        return {cases:{read:()=>test('case',()=>expect(constructor).toBe(1))}}}";
    let paths = ["inherited.test.ts", "own.test.ts"];
    let files = [
        (
            paths[0],
            "import {make} from './factory';const r=make({});r.cases.read()",
        ),
        (
            paths[1],
            "import {make} from './factory';const r=make({constructor:1});r.cases.read()",
        ),
        ("factory.ts", inherited_factory),
    ];
    let results: Vec<_> = runs(&files, &[&[paths[0]], &[paths[1]]])
        .into_iter()
        .map(|mut run| run.remove(0))
        .collect();
    assert!(
        results[0]
            .tests
            .iter()
            .all(|case| case.exclusion == Some(Exclusion::RegisteredElsewhere)),
        "{:?}",
        results[0].tests
    );
    assert_eq!(results[1].tests.len(), 1, "{:?}", results[1].tests);
    assert!(
        results[1].tests[0].exclusion.is_none(),
        "{:?}",
        results[1].tests
    );
    let outcome = owned_outcome(paths.iter().copied().zip(results).collect());
    assert_rule_absent(outcome, crate::model::Rule::CrossFileDuplicate);

    let nested_factory =
        "import {test,expect} from 'vitest';export function make({ignored:{},value}){\
        return {cases:{read:()=>test('case',()=>expect(value).toBe(1))}}}";
    let paths = ["missing-nested.test.ts", "present-nested.test.ts"];
    let files = [
        (
            paths[0],
            "import {make} from './factory';const r=make({value:1});r.cases.read()",
        ),
        (
            paths[1],
            "import {make} from './factory';const r=make({ignored:{},value:1});r.cases.read()",
        ),
        ("factory.ts", nested_factory),
    ];
    let nested_results: Vec<_> = runs(&files, &[&[paths[0]], &[paths[1]]])
        .into_iter()
        .map(|mut run| run.remove(0))
        .collect();
    assert_all_wrappers_refused(&nested_results);
    let outcome = owned_outcome(paths.iter().copied().zip(nested_results).collect());
    assert_rule_absent(outcome, crate::model::Rule::CrossFileDuplicate);

    for transform in ["async fn=>fn", "function*(fn){return fn}"] {
        let factory = format!(
            "import {{test}} from 'vitest';export function make(){{const identity={transform};\
             return {{cases:{{read:()=>identity(test)('case',()=>{{}})}}}}}}"
        );
        let corpus = factory_corpus(
            &factory,
            "import {make} from './factory';const r=make();r.cases.read()",
        );
        assert!(
            corpus
                .tests
                .iter()
                .any(|case| case.exclusion == Some(Exclusion::RegisteredElsewhere)),
            "{transform}: {:?}",
            corpus.tests
        );
    }

    for (factory, call) in [
        (
            "import {test} from 'vitest';export function make(unused=test('hidden',()=>{})){\
             return {cases:{read:()=>test('case',()=>{})}}}",
            "make()",
        ),
        (
            "import {test} from 'vitest';export function make({unused=boom()}){\
             return {cases:{read:()=>test('case',()=>{})}}}",
            "make({})",
        ),
    ] {
        let caller = format!("import {{make}} from './factory';const r={call};r.cases.read()");
        let corpus = corpora(
            &[("case.test.ts", &caller), ("factory.ts", factory)],
            &["case.test.ts"],
        )
        .remove(0);
        assert!(
            corpus
                .tests
                .iter()
                .any(|case| case.exclusion == Some(Exclusion::RegisteredElsewhere)),
            "{factory}: {:?}",
            corpus.tests
        );
    }

    for condition in ["test('hidden',()=>{})", "boom()"] {
        let factory = format!(
            "import {{test}} from 'vitest';export function make(){{\
             const conditional=fn=>fn.runIf({condition});\
             return {{cases:{{read:()=>conditional(test)('case',()=>{{}})}}}}}}"
        );
        let corpus = factory_corpus(
            &factory,
            "import {make} from './factory';const r=make();r.cases.read()",
        );
        assert!(
            corpus
                .tests
                .iter()
                .any(|case| case.exclusion == Some(Exclusion::RegisteredElsewhere)),
            "{condition}: {:?}",
            corpus.tests
        );
    }

    let mutable_factory = "import {test,expect} from 'vitest';export function make(){\
        const id=fn=>fn;return {cases:{\
        left:(x,y)=>id(test)('left',()=>{x=2;expect(y).toBe(1)}),\
        right:(x,y)=>id(test)('right',()=>{y=2;expect(y).toBe(1)})}}}";
    let mutable = corpora(
        &[
            (
                "mutable.test.ts",
                "import {make} from './factory';const r=make();r.cases.left(1,1);r.cases.right(1,1)",
            ),
            ("factory.ts", mutable_factory),
        ],
        &["mutable.test.ts"],
    )
    .remove(0);
    assert_eq!(mutable.tests.len(), 3, "{:?}", mutable.tests);
    assert!(
        mutable
            .tests
            .iter()
            .all(|case| case.exclusion == Some(Exclusion::RegisteredElsewhere)),
        "{:?}",
        mutable.tests
    );
    let outcome = owned_findings("mutable.test.ts", mutable);
    assert_rule_absent(outcome, crate::model::Rule::DuplicateTest);

    let captured_factory = "import {test,expect} from 'vitest';export function make(mode){\
        function get(){return mode}return {cases:{read:()=>test('case',()=>expect(get()).toBe(1))}}}";
    let paths = ["captured-a.test.ts", "captured-b.test.ts"];
    let files = [
        (
            paths[0],
            "import {make} from './factory';const r=make(1);r.cases.read()",
        ),
        (
            paths[1],
            "import {make} from './factory';const r=make(2);r.cases.read()",
        ),
        ("factory.ts", captured_factory),
    ];
    let captured_results: Vec<_> = runs(&files, &[&[paths[0]], &[paths[1]]])
        .into_iter()
        .map(|mut run| run.remove(0))
        .collect();
    assert_all_wrappers_refused(&captured_results);
    let outcome = owned_outcome(paths.iter().copied().zip(captured_results).collect());
    assert_rule_absent(outcome, crate::model::Rule::CrossFileDuplicate);

    let nested_callable_factory = "import {test,expect} from 'vitest';export function make(mode){\
        function get(){return ()=>mode}return {cases:{\
        read:()=>test('case',()=>expect(get()()).toBe(1))}}}";
    let files = [
        (
            paths[0],
            "import {make} from './factory';const r=make(1);r.cases.read()",
        ),
        (
            paths[1],
            "import {make} from './factory';const r=make(2);r.cases.read()",
        ),
        ("factory.ts", nested_callable_factory),
    ];
    let nested_results = corpora(&files, &paths);
    assert_all_wrappers_refused(&nested_results);
    let outcome = owned_outcome(paths.iter().copied().zip(nested_results).collect());
    assert_rule_absent(outcome, crate::model::Rule::CrossFileDuplicate);

    let sibling_factory = "import {test,expect} from 'vitest';let state=0;const id=fn=>fn;\
        export function make(){return {cases:{\
        write:()=>id(test)('write',()=>{state=1}),\
        read:()=>id(test)('read',()=>expect(state).toBe(0))}}}";
    let files = [
        (
            paths[0],
            "import {make} from './factory';const r=make();r.cases.write();r.cases.read()",
        ),
        (
            paths[1],
            "import {make} from './factory';const r=make();r.cases.read()",
        ),
        ("factory.ts", sibling_factory),
    ];
    let sibling_results = corpora(&files, &paths);
    let read_cases: Vec<_> = sibling_results
        .iter()
        .flat_map(|corpus| &corpus.tests)
        .filter(|case| case.title.as_deref() == Some("read"))
        .collect();
    assert_eq!(read_cases.len(), 2, "{sibling_results:?}");
    assert_eq!(
        read_cases[0].exclusion,
        Some(Exclusion::OrderDependentState),
        "{sibling_results:?}"
    );
    assert_eq!(read_cases[1].exclusion, None, "{sibling_results:?}");
    let outcome = owned_outcome(paths.iter().copied().zip(sibling_results).collect());
    assert_rule_absent(outcome, crate::model::Rule::CrossFileDuplicate);

    let redeclared_transform = "import {test} from 'vitest';export function make(){\
        function id(fn){return fn}function id(fn){return fn.fails}\
        return {cases:{read:()=>id(test)('derived',()=>{})}}}";
    let source = "import {test} from 'vitest';import {make} from './factory';\
        const r=make();r.cases.read();test('ordinary',()=>{})";
    let corpus = corpora(
        &[
            ("redeclared-transform.test.ts", source),
            ("factory.ts", redeclared_transform),
        ],
        &["redeclared-transform.test.ts"],
    )
    .remove(0);
    assert!(
        corpus
            .tests
            .iter()
            .any(|case| case.exclusion == Some(Exclusion::RegisteredElsewhere)),
        "{:?}",
        corpus.tests
    );
    let outcome = owned_findings("redeclared-transform.test.ts", corpus);
    assert_rule_absent(outcome, crate::model::Rule::DuplicateTest);
}

/// Direct runner expansion retains JavaScript's harmless arity differences and refuses a
/// parameter whose runtime binding is replaced by a hoisted declaration.
#[test]
fn returned_transform_aliases_require_initialized_bindings() {
    for (setup, admitted) in [
        ("const second=only;", true),
        ("const second=first;const first=only;", false),
    ] {
        let factory = format!(
            "import {{test,expect}} from 'vitest';import {{only}} from './only';\
             export function make(){{{setup}return {{cases:{{read:()=>\
             second(test)('alias',()=>expect(1).toBe(1))}}}}}}"
        );
        let corpus = corpora(
            &[
                (
                    "alias.test.ts",
                    "import {make} from './factory';const r=make();r.cases.read()",
                ),
                ("factory.ts", &factory),
                ("only.ts", "export function only(fn){return fn}"),
            ],
            &["alias.test.ts"],
        )
        .remove(0);
        if admitted {
            assert_eq!(corpus.tests.len(), 1, "{:?}", corpus.tests);
            assert_eq!(corpus.tests[0].exclusion, None);
        } else {
            assert_eq!(corpus.tests.len(), 2, "{:?}", corpus.tests);
            assert!(corpus
                .tests
                .iter()
                .all(|case| case.exclusion == Some(Exclusion::RegisteredElsewhere)));
        }
    }
}

/// Mutation facts cross factory instances and empty local factories still execute their setup.
#[test]
fn returned_batches_share_mutation_and_require_initialized_factories() {
    let factory = include_str!("../../fixtures/oracle/factory-batch-mutation/factory.ts");
    let results = corpora(
        &[
            (
                "a.test.ts",
                include_str!("../../fixtures/oracle/factory-batch-mutation/a.test.ts"),
            ),
            (
                "b.test.ts",
                include_str!("../../fixtures/oracle/factory-batch-mutation/b.test.ts"),
            ),
            ("factory.ts", factory),
        ],
        &["a.test.ts", "b.test.ts"],
    );
    assert_mutation_reader(&results);
    let reversed = corpora(
        &[
            (
                "reversed.test.ts",
                include_str!("../../fixtures/oracle/factory-batch-mutation/reversed.test.ts"),
            ),
            ("factory.ts", factory),
        ],
        &["reversed.test.ts"],
    )
    .remove(0);
    assert_eq!(reversed.tests.len(), 2);
    assert_eq!(
        reversed.tests[0].exclusion,
        Some(Exclusion::OrderDependentState)
    );
    for (body, admitted) in [
        (
            include_str!("../../fixtures/oracle/factory-initialization/late-call.test.ts"),
            false,
        ),
        (
            include_str!("../../fixtures/oracle/factory-initialization/late-read.test.ts"),
            false,
        ),
        (
            include_str!("../../fixtures/oracle/factory-initialization/control.test.ts"),
            true,
        ),
    ] {
        let result = corpora(
            &[
                ("case.test.ts", body),
                (
                    "runner.ts",
                    include_str!("../../fixtures/oracle/factory-initialization/runner.ts"),
                ),
            ],
            &["case.test.ts"],
        )
        .remove(0);
        assert!(!result.tests.is_empty());
        assert_eq!(
            result.tests.iter().all(|test| test.exclusion.is_none()),
            admitted,
            "{body}: {:?}",
            result.tests
        );
    }
}

/// Captured setup strings must pay for every leaf's rendered substitutions.
#[test]
fn returned_factory_capture_work_refuses_amplification() {
    let factory = include_str!("../../fixtures/oracle/factory-resource-work/copies.ts");
    let caller = include_str!("../../fixtures/oracle/factory-resource-work/copies.test.ts");
    let analyze = |factory: &str, caller: &str| {
        corpora(
            &[("copies.ts", factory), ("case.test.ts", caller)],
            &["case.test.ts"],
        )
        .remove(0)
    };
    let refused = analyze(factory, caller);
    assert_eq!(refused.tests.len(), 2, "{:?}", refused.tests);
    assert!(refused.tests.iter().all(|case| case.exclusion.is_some()));
    let caller = include_str!("../../fixtures/oracle/factory-resource-work/copies-control.test.ts");
    let retained = analyze(factory, caller);
    assert_eq!(retained.tests.len(), 2, "{:?}", retained.tests);
    assert!(retained.tests.iter().all(|case| case.exclusion.is_none()));
    assert_eq!(retained.tests[0].key, retained.tests[1].key);
    let outcome = owned_findings("case.test.ts", retained);
    assert!(outcome
        .findings
        .iter()
        .any(|finding| finding.rule == crate::model::Rule::DuplicateTest));
}

/// Proved local returned leaves use their invocation frames exactly once.
#[test]
fn returned_local_leaves_preserve_equal_and_conflicting_frames() {
    let source = include_str!("../../fixtures/oracle/factory-local-leaves/case.test.ts");
    for source in [
        source,
        include_str!("../../fixtures/oracle/factory-local-leaves/const.test.ts"),
        include_str!("../../fixtures/oracle/factory-local-leaves/overload.test.ts"),
        include_str!("../../fixtures/oracle/factory-local-leaves/unused.test.ts"),
    ] {
        let corpus = corpora(&[("case.test.ts", source)], &["case.test.ts"]).remove(0);
        assert_eq!(corpus.tests.len(), 3, "{:?}", corpus.tests);
        assert!(corpus.tests.iter().all(|case| case.exclusion.is_none()));
        assert_eq!(corpus.tests[0].key, corpus.tests[1].key);
        assert_ne!(corpus.tests[0].key, corpus.tests[2].key);
        let outcome = owned_findings("case.test.ts", corpus);
        let duplicates: Vec<_> = outcome
            .findings
            .iter()
            .filter(|finding| finding.rule == crate::model::Rule::DuplicateTest)
            .collect();
        assert_eq!(duplicates.len(), 1, "{:?}", outcome.findings);
    }
    for source in [
        format!("{source}\nconst escaped=make"),
        source.replace("a.read()", "make=()=>({read:()=>{}});a.read()"),
    ] {
        let corpus = corpora(&[("case.test.ts", &source)], &["case.test.ts"]).remove(0);
        assert!(!corpus.tests.is_empty());
        assert!(corpus.tests.iter().any(|case| case.exclusion.is_some()));
        assert_rule_absent(
            owned_findings("case.test.ts", corpus),
            crate::model::Rule::DuplicateTest,
        );
    }
}

/// Derived conditions retain discovery and identity while controlling hook activation.
#[test]
fn derived_conditional_registration_preserves_activation() {
    let factory = include_str!("../../fixtures/oracle/factory-conditional-activation/factory.ts");
    let source = include_str!("../../fixtures/oracle/factory-conditional-activation/case.test.ts");
    for (input, truthy) in [
        ("false", false),
        ("true", true),
        ("0", false),
        ("-0", false),
        ("null", false),
        ("''", false),
        ("1", true),
        ("-2", true),
        ("'x'", true),
    ] {
        let caller = source.replace("make(false)", &format!("make({input})"));
        let corpus = factory_corpus(factory, &caller);
        assert_eq!(corpus.tests.len(), 4, "{input}: {:?}", corpus.tests);
        assert!(corpus.tests.iter().all(|case| case.exclusion.is_none()));
        for (case, inert) in corpus.tests.iter().zip([!truthy, truthy, false, true]) {
            assert_eq!(case.inert, inert, "{input}: {:?}", corpus.tests);
            assert_eq!(case.witnesses_hooks(), !inert, "{input}");
        }
        if !truthy {
            assert_ne!(corpus.tests[0].key, corpus.tests[2].key, "{input}");
        }
    }
}

/// An ordinary imported reader observes writes registered by a factory in the same module.
#[test]
fn ordinary_runner_frames_share_factory_mutation_facts() {
    let results = corpora(
        &[
            (
                "a.test.ts",
                include_str!("../../fixtures/oracle/factory-mixed-mutation/a.test.ts"),
            ),
            (
                "b.test.ts",
                include_str!("../../fixtures/oracle/factory-mixed-mutation/b.test.ts"),
            ),
            (
                "factory.ts",
                include_str!("../../fixtures/oracle/factory-mixed-mutation/factory.ts"),
            ),
        ],
        &["a.test.ts", "b.test.ts"],
    );
    assert_mutation_reader(&results);
}

/// Direct helpers retain harmless arity differences while refusing replaced parameter bindings.
#[test]
fn runner_arity_and_parameter_redeclaration_keep_javascript_semantics() {
    let helper = "import {test,expect} from 'vitest';export function run(unused){test('constant',()=>expect(1).toBe(1))}";
    let paths = ["missing.test.ts", "extra.test.ts"];
    let files = [
        (paths[0], "import {run} from './helper';run()"),
        (paths[1], "import {run} from './helper';run(1,2)"),
        ("helper.ts", helper),
    ];
    let arity_results = corpora(&files, &paths);
    assert!(
        arity_results
            .iter()
            .flat_map(|corpus| &corpus.tests)
            .all(|case| case.exclusion.is_none()),
        "{arity_results:?}"
    );
    let outcome = owned_outcome(paths.iter().copied().zip(arity_results).collect());
    assert_eq!(
        outcome
            .findings
            .iter()
            .filter(|finding| finding.rule == crate::model::Rule::CrossFileDuplicate)
            .count(),
        1,
        "{:?}",
        outcome.findings
    );

    let redeclared = "import {test,expect} from 'vitest';export function run(a){function a(){};\
        test('redeclared',()=>expect(a).toBe(1))}";
    let ordinary = "import {test,expect} from 'vitest';export function run(a){\
        test('ordinary',()=>expect(a).toBe(1))}";
    let paths = ["redeclared.test.ts", "ordinary.test.ts"];
    let files = [
        (paths[0], "import {run} from './redeclared';run(1)"),
        (paths[1], "import {run} from './ordinary';run(1)"),
        ("redeclared.ts", redeclared),
        ("ordinary.ts", ordinary),
    ];
    let redeclared_results = corpora(&files, &paths);
    assert_eq!(
        redeclared_results
            .iter()
            .map(|corpus| corpus.tests.len())
            .sum::<usize>(),
        2,
        "{redeclared_results:?}"
    );
    let outcome = owned_outcome(paths.iter().copied().zip(redeclared_results).collect());
    assert_rule_absent(outcome, crate::model::Rule::CrossFileDuplicate);
}

/// A participant is named the way a report spells it: the suite path, then the title, when every
/// segment is spelled; one dynamic segment leaves the whole path unnamed.
#[test]
fn full_title_joins_the_suite_path_with_the_title_when_every_segment_is_spelled() {
    let corpus = corpora(
        &[(
            "a.test.ts",
            "import { test, describe } from 'vitest'
describe('outer', () => {
  test('inner', () => { expect(1).toBe(1) })
  const name = dynamic();
  describe(name, () => {
    test('under dynamic', () => { expect(1).toBe(1) })
  })
})
test('plain', () => { expect(1).toBe(1) })
",
        )],
        &["a.test.ts"],
    )
    .remove(0);
    let titles: HashMap<String, Option<String>> = corpus
        .tests
        .into_iter()
        .map(|test| (test.title.unwrap_or_default(), test.full_title))
        .collect();
    assert_eq!(titles["inner"].as_deref(), Some("outer > inner"));
    assert_eq!(
        titles["under dynamic"], None,
        "a dynamic suite title leaves the participant unnamed"
    );
    assert_eq!(titles["plain"].as_deref(), Some("plain"));
}

/// An options object marks a case inert the way the chain does, only for a literal `true`.
#[test]
fn a_literal_skip_or_todo_option_marks_a_case_inert() {
    let source = "import { test, expect } from 'vitest'\n\
                  test('skipped', { skip: true }, () => { expect(1).toBe(1) })\n\
                  test('planned', { todo: true }, () => { expect(1).toBe(1) })\n\
                  test('off', { skip: false }, () => { expect(1).toBe(1) })\n\
                  test('computed', { skip: process.env.CI }, () => { expect(1).toBe(1) })\n\
                  test('timed', { timeout: 5 }, () => { expect(1).toBe(1) })\n";
    let corpus = corpora(&[("a.test.ts", source)], &["a.test.ts"]).remove(0);
    let inert: HashMap<Option<&str>, bool> = corpus
        .tests
        .iter()
        .map(|test| (test.title.as_deref(), test.inert))
        .collect();
    assert!(inert[&Some("skipped")] && inert[&Some("planned")]);
    assert!(!inert[&Some("off")] && !inert[&Some("computed")] && !inert[&Some("timed")]);
}

/// `skip` and `todo` change nothing a test checks, so they are not keyed -- but a report marks
/// the participant as inert, so the corpus carries that beside the key.
#[test]
fn skip_marks_a_case_inert_without_changing_its_key() {
    let body = "import { test } from 'vitest'\ntest.skip('same', () => { expect(1).toBe(1) })\ntest.todo('planned')\ntest('eager', () => { expect(1).toBe(1) })\n";
    let corpus = corpora(&[("a.test.ts", body)], &["a.test.ts"]).remove(0);
    let inert: HashMap<Option<&str>, bool> = corpus
        .tests
        .iter()
        .map(|test| (test.title.as_deref(), test.inert))
        .collect();
    assert!(inert[&Some("same")]);
    assert!(inert[&Some("planned")]);
    assert!(!inert[&Some("eager")]);
    let skipped = corpora(&[("a.test.ts", body)], &["a.test.ts"])
        .remove(0)
        .tests
        .remove(0);
    let plain = corpora(
        &[(
            "a.test.ts",
            "import { test } from 'vitest'\ntest('same', () => { expect(1).toBe(1) })\n",
        )],
        &["a.test.ts"],
    )
    .remove(0)
    .tests
    .remove(0);
    assert_eq!(
        skipped.key, plain.key,
        "inertness is recorded beside the key, never inside it: skip is not what the test checks"
    );
    assert_ne!(skipped.inert, plain.inert);
}

/// Exact runtime names from the owned formatter controls; uncertain coercions must stay silent.
#[test]
fn owned_name_formats_match_runtime_without_widening_unknowns() {
    assert_owned_names(
        include_str!("../../fixtures/oracle/name-collisions/formats.test.ts"),
        "formats.test.ts",
        32,
        1,
        &[
            "constant",
            "array 1,,2,3",
            "value 2",
            "for A 1",
            "for B 2",
            "index 0/1",
            "index 1/2",
            "namedTitle",
        ],
    );
}

/// A title Vitest renders differently from a literal never collides with it; `verify-titles` pins
/// every collision here to the runtime's own titles.
#[test]
fn owned_rendering_matches_runtime_or_refuses() {
    assert_owned_names(
        include_str!("../../fixtures/oracle/name-collisions/rendering.test.ts"),
        "rendering.test.ts",
        34,
        0,
        &[
            "position y",
            "scalar first q",
            "index x",
            "next position y",
            "truncated 1",
            "missing undefined",
            "each null null",
            "each number 0",
        ],
    );
}

/// Checks that every collected case retains its row identity before comparing row findings.
fn owned_row_corpus(source: &str, tests: usize, excluded: usize) -> FileCorpus {
    let corpus = counted_corpus(source, "cases.test.ts", tests, excluded);
    assert!(corpus.tests.iter().all(|case| case.row.is_some()));
    corpus
}

/// Dynamic table titles refuse before row proofs, retaining every case and readable-row findings.
#[test]
fn dynamic_row_titles_refuse_before_identity_and_retain_readable_rows() {
    let source = include_str!("../../fixtures/oracle/row-identity-prerequisites/cases.test.ts");
    let corpus = owned_row_corpus(source, 12, 3);
    assert!(corpus.tests[..3].iter().all(|case| {
        case.exclusion == Some(Exclusion::UnresolvedTitle)
            && case.row_class.is_none()
            && case.name.is_none()
    }));
    assert!(corpus.tests[3..6]
        .iter()
        .all(|case| case.exclusion.is_none() && case.row_class.is_some()));
    assert_eq!(corpus.tests[3].row_class, corpus.tests[4].row_class);
    assert_ne!(corpus.tests[3].row_class, corpus.tests[5].row_class);
    assert_owned_row_findings(corpus, &[("positive 1", 2)]);
}

/// The comparison names of a file's cases, sorted, with unnamed cases left out.
fn sorted_names(corpus: &FileCorpus) -> Vec<String> {
    let mut names: Vec<_> = corpus
        .tests
        .iter()
        .filter_map(|case| case.name.as_ref().map(|name| name.join(" > ")))
        .collect();
    names.sort();
    names
}

/// A title a `let` computes from the enclosing suite row is the one Vitest gives each strategy, so
/// a repeated row is reported within its strategy and never across strategies.
#[test]
fn row_computed_titles_follow_each_strategy() {
    let source = include_str!("../../fixtures/oracle/row-computed-titles/strategies.test.ts");
    let corpus = counted_corpus(source, "cases.test.ts", 18, 0);
    let mut expected = Vec::new();
    for (strategy, format) in [
        ("default", "{}"),
        ("with-variant", "focus:{}"),
        ("important", "{}!"),
        ("prefix", "tw:{}"),
    ] {
        let spell = |candidate: &str| format.replace("{}", candidate);
        for (index, (input, output)) in [("flex", "flex"), ("grid", "block"), ("flex", "flex")]
            .into_iter()
            .enumerate()
        {
            expected.push(format!(
                "{strategy} > {} → {} ({index})",
                spell(input),
                spell(output)
            ));
        }
    }
    // A title without `%#`, so its repeated row is reported.
    for strategy in ["plain", "important"] {
        let mark = if strategy == "plain" { "" } else { "!" };
        for (input, output) in [("flex", "flex"), ("grid", "block"), ("flex", "flex")] {
            expected.push(format!(
                "repeat {strategy} > {input}{mark} → {output}{mark}"
            ));
        }
    }
    expected.sort();
    assert_eq!(sorted_names(&corpus), expected);
    let outcome = owned_findings("cases.test.ts", corpus);
    let mut groups: Vec<Vec<String>> = outcome
        .findings
        .iter()
        .filter(|finding| finding.rule == crate::model::Rule::DuplicateEachRow)
        .map(|finding| finding.titles.clone())
        .collect();
    groups.sort();
    assert_eq!(
        groups,
        [
            [
                "repeat important > flex! → flex!",
                "repeat important > flex! → flex!"
            ],
            ["repeat plain > flex → flex", "repeat plain > flex → flex"],
        ]
    );
}

/// A `let` title is read only when its writes are `=` statements the declaring body runs before
/// the read, or, inside its suite callbacks, by the time it returns, under decided branches. The
/// suite row values reach titles a test spells from them.
#[test]
fn let_titles_replay_direct_writes_and_refuse_the_rest() {
    let admitted = include_str!("../../fixtures/oracle/row-computed-titles/admitted.test.ts");
    let corpus = counted_corpus(admitted, "cases.test.ts", 11, 0);
    assert_eq!(
        sorted_names(&corpus),
        [
            "module > module after",
            "outer > inner > nested after",
            "plain let",
            "second",
            "x > base-x",
            "x > x",
            "x > x as template",
            "y > base-other",
            "y > y",
            "y > y as template",
            "é-é𝒳",
        ]
    );
    let refused = include_str!("../../fixtures/oracle/row-computed-titles/refusals.test.ts");
    let corpus = counted_corpus(refused, "cases.test.ts", 11, 11);
    assert!(corpus
        .tests
        .iter()
        .all(|case| case.exclusion == Some(Exclusion::UnresolvedTitle) && case.name.is_none()));
    // A module that may replace `replaceAll` keeps its runtime title unknown.
    let patched = include_str!("../../fixtures/oracle/row-computed-titles/patched.test.ts");
    let corpus = counted_corpus(patched, "cases.test.ts", 1, 1);
    assert_eq!(corpus.tests[0].exclusion, Some(Exclusion::UnresolvedTitle));
    // A suite callback a sibling writes in, a body that may return early or that awaits, and a
    // callback that runs while the body does.
    let deferred = include_str!("../../fixtures/oracle/row-computed-titles/deferred.test.ts");
    let corpus = counted_corpus(deferred, "cases.test.ts", 6, 5);
    assert_eq!(
        corpus
            .tests
            .iter()
            .filter(|case| case.exclusion == Some(Exclusion::UnresolvedTitle))
            .count(),
        5
    );
}

/// Pins the exact duplicate-row groups and their common source locations.
fn assert_owned_row_findings(corpus: FileCorpus, expected: &[(&str, usize)]) {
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

/// The owned runtime source pins input equality, observability and rendering as final findings.
#[test]
fn owned_duplicate_rows_require_proven_inputs_and_keep_every_group() {
    let source = include_str!("../../fixtures/oracle/duplicate-rows/cases.test.ts");
    let corpus = owned_row_corpus(source, 75, 2);
    assert_eq!(
        corpus
            .tests
            .iter()
            .filter(|case| case.row_class.is_some())
            .count(),
        57
    );
    let expected = [
        ("scalar 1", 2),
        ("ignored 1", 2),
        ("rest repeat", 2),
        ("whole 3 4", 2),
        ("object", 2),
        ("groups 1", 2),
        ("groups 2", 2),
        ("spanning", 2),
        ("spanning", 2),
        ("cluster", 5),
        ("primitive 7", 2),
        ("literal array", 2),
        ("empty row", 2),
        ("unicode é😀", 2),
        ("encoded title \u{fffd}d800", 2),
        ("whole const 1", 2),
    ];
    assert_owned_row_findings(corpus, &expected);
}

/// Erased wrappers and outer holes preserve the runtime's rows, names and input distinctions.
#[test]
fn owned_wrapped_sparse_tables_keep_rows_and_original_indexes() {
    let source = include_str!("../../fixtures/oracle/wrapped-sparse-tables/cases.test.ts");
    let corpus = owned_row_corpus(source, 40, 2);
    let indexes = |line| {
        corpus
            .tests
            .iter()
            .filter(|case| case.span.start.line == line)
            .map(|case| case.row.unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(indexes(14), [1, 3, 4]);
    assert_eq!(indexes(15), [1, 3, 4]);
    assert_eq!(indexes(19), [0, 2], "undefined is not an elision");
    assert_eq!(indexes(25), [1, 3], "exclusions keep physical indexes too");
    let titles: Vec<_> = corpus
        .tests
        .iter()
        .filter(|case| matches!(case.span.start.line, 16 | 17))
        .map(|case| case.name.as_ref().unwrap().join(" > "))
        .collect();
    assert_eq!(
        titles,
        [
            "each index 1 position 2",
            "each index 3 position 4",
            "for index 1 position 2",
            "for index 3 position 4"
        ]
    );
    let expected = [
        "plain 1",
        "const 3",
        "satisfies 5",
        "asserted 7",
        "nonnull 9",
        "nested 11",
        "whole 13",
        "sparse scalar 15",
        "sparse spread 17",
        "sparse whole 19",
    ];
    assert_owned_row_findings(corpus, &expected.map(|title| (title, 2)));
}

/// Repeated mock aliases in the owned project retain the exact duplicate with bounded resolution.
#[test]
fn mock_alias_corpus_keeps_the_finding_with_one_lookup_per_binding() {
    let source =
        include_str!("../../fixtures/recall/duplicate-test-with-mock-aliases/case.test.ts");
    let dep = include_str!("../../fixtures/recall/duplicate-test-with-mock-aliases/dep.ts");
    crate::inventory::take_mock_bindings();
    let corpus = corpora(
        &[("case.test.ts", source), ("dep.ts", dep)],
        &["case.test.ts"],
    )
    .remove(0);
    assert_eq!(corpus.tests.len(), 3);
    assert!(corpus.tests.iter().all(|case| case.exclusion.is_none()));
    let findings = owned_findings("case.test.ts", corpus).findings;
    let [duplicate] = findings.as_slice() else {
        panic!("expected one duplicate, got {findings:?}");
    };
    assert_eq!(duplicate.rule, crate::model::Rule::DuplicateTest);
    assert_eq!(
        duplicate.titles,
        ["reads the value", "reads the same value"]
    );
    assert_eq!(crate::inventory::take_mock_bindings(), 4);
}

/// Run rules over already-counted owned cases with the built-in severities.
fn owned_findings(path: &str, corpus: FileCorpus) -> crate::rules::Outcome {
    owned_outcome(vec![(path, corpus)])
}

/// Run rules over the already-counted owned cases of several files, as one run reports them.
fn owned_outcome(corpora: Vec<(&str, FileCorpus)>) -> crate::rules::Outcome {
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

/// A derived suite table has no proven prefix yet; a direct suite retains row detection.
#[test]
fn row_names_refuse_derived_suite_prefixes() {
    let source = format!("{HEADER}\nconst suite = describe.each(['a', 'b']);\n\
        suite('scope %s', () => {{ test.each([[1], [1]])('row', value => expect(value).toBe(1)) }});\n\
        describe('scope', () => {{ test.each([[1], [1]])('row', value => expect(value).toBe(1)) }});\n\
        import {{ suite as imported }} from './suite';\n\
        imported('imported %s', () => {{ test.each([[1], [1]])('row', value => expect(value).toBe(1)) }});");
    let corpus = corpora(
        &[
            ("cases.test.ts", &source),
            (
                "suite.ts",
                "import { describe } from 'vitest'; export const suite = describe.each(['a', 'b'])",
            ),
        ],
        &["cases.test.ts"],
    )
    .remove(0);
    assert_eq!(corpus.tests.len(), 7);
    assert_eq!(
        corpus
            .tests
            .iter()
            .filter(|case| case.exclusion == Some(Exclusion::RegisteredElsewhere))
            .count(),
        1
    );
    assert_eq!(
        corpus
            .tests
            .iter()
            .filter(|case| case.row.is_some())
            .count(),
        6
    );
    let findings = owned_findings("cases.test.ts", corpus).findings;
    let rows: Vec<_> = findings
        .iter()
        .filter(|finding| finding.rule == crate::model::Rule::DuplicateEachRow)
        .collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].titles, ["scope > row", "scope > row"]);
}

mod suites;

mod bench_admission;
mod bindings;
mod hooks;
mod parameters;

/// The permanent owned positive is extracted before its directional finding is inspected.
#[test]
fn subsumption_owned_positive_reaches_final_findings() {
    let source = include_str!("../../fixtures/duplicates/subsumed-smoke-subset.test.ts");
    let corpus = corpora(&[("a.test.ts", source)], &["a.test.ts"]).remove(0);
    assert_eq!(corpus.tests.len(), 2);
    assert!(corpus
        .tests
        .iter()
        .all(|case| case.exclusion.is_none() && case.trace_complete));
    let config = subsumption_config();
    let result = crate::rules::run(&[("a.test.ts".into(), corpus.tests)], &config);
    let findings: Vec<_> = result
        .findings
        .iter()
        .filter(|f| f.rule == crate::model::Rule::SubsumedTest)
        .collect();
    assert_eq!(findings.len(), 1);
    assert_eq!(
        findings[0].titles,
        [
            "cart > applies the coupon",
            "cart > applies the coupon and recalculates"
        ]
    );
}

/// The permanent placeholder regression retains extraction while refusing the new rule.
#[test]
fn subsumption_placeholder_is_not_evidence() {
    let source = include_str!("../../fixtures/duplicates/not-subsumed-placeholder.test.ts");
    let corpus = corpora(&[("a.test.ts", source)], &["a.test.ts"]).remove(0);
    assert_eq!(corpus.tests.len(), 2);
    assert!(corpus
        .tests
        .iter()
        .all(|case| case.exclusion.is_none() && case.trace_complete));
    assert!(corpus.tests[0].subsumption_key.is_none());
    assert!(corpus.tests[1].subsumption_key.is_some());
    let config = subsumption_config();
    let result = crate::rules::run(&[("a.test.ts".into(), corpus.tests)], &config);
    assert!(result
        .findings
        .iter()
        .all(|f| f.rule != crate::model::Rule::SubsumedTest));
}

/// Placeholder spellings are refused while a one-event assertion about real data is retained.
#[test]
fn subsumption_placeholder_family_and_retention() {
    for body in [
        "() => null",
        "() => undefined",
        "() => void 0",
        "() => todo()",
        "() => pending()",
        "() => Promise.resolve()",
        "async () => await pending()",
        "() => { return expect(true).toBe(true) }",
        "function () { expect(true).toBe(true) }",
    ] {
        let source = format!("import {{test, expect}} from 'vitest'; test('stub', {body});");
        let corpus = corpora(&[("a.test.ts", &source)], &["a.test.ts"]).remove(0);
        assert_eq!(corpus.tests.len(), 1, "{body}");
        assert!(corpus.tests[0].subsumption_key.is_none(), "{body}");
    }
    let source = "import {test,expect} from 'vitest'; test('real',()=>expect(value).toBe(true));";
    let corpus = corpora(&[("a.test.ts", source)], &["a.test.ts"]).remove(0);
    assert_eq!(corpus.tests.len(), 1);
    assert!(corpus.tests[0].subsumption_key.is_some());
}

/// Checks final subsumption claims only after the owned source's extraction is accounted for.
fn subsumption_claim_count(source: &str, count: usize) -> usize {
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

/// A larger trace can subsume a smaller one only on the same invocation schedule.
#[test]
fn subsumption_requires_equal_repeat_counts() {
    let source = "import {test, expect} from 'vitest';
        test('short', {repeats: 1}, () => {expect(value).toBe(1)});
        test('long', {repeats: 2}, () => {expect(value).toBe(1);expect(other).toBe(2)});";
    assert_eq!(subsumption_claim_count(source, 2), 0);
    assert_eq!(
        subsumption_claim_count(&source.replace("repeats: 1", "repeats: 2"), 2),
        1
    );
}

/// A wrapped skip marks its test inert and a wrapped suite withholds subsumption for its child.
#[test]
fn wrapped_options_mark_inert_cases() {
    let tests = by_title(include_str!(
        "../../fixtures/recall/subsumed-test-wrapped-options/run.test.ts"
    ));
    assert_eq!(tests.len(), 8);
    assert!(tests.values().all(|case| case.exclusion.is_none()));
    assert!(tests["skipped larger"].inert);
    assert!(tests["pending larger"].subsumption_key.is_none());
    assert!(!tests["running larger"].inert);
}

/// An undefined override under an explicit suite count depends on runner merge semantics.
#[test]
fn repeat_overrides_need_proven_counts() {
    let tests = by_title(
        "import {test, describe, expect} from 'vitest';
        const count = 2 as const;
        describe('outer', {repeats: count}, () => {
            test('inherited', () => expect(1).toBe(1));
            test('fixed', {repeats: 2}, () => expect(1).toBe(1));
            test('undefined', {repeats: undefined}, () => expect(1).toBe(1));
            test('invalid', {repeats: -1}, () => expect(1).toBe(1));
            test('timed', () => expect(1).toBe(1), 120_000 * 3);
        });",
    );
    assert_eq!(tests.len(), 5);
    for title in ["inherited", "fixed", "timed"] {
        assert_eq!(tests[title].exclusion, None);
    }
    assert_eq!(tests["inherited"].key, tests["fixed"].key);
    for title in ["undefined", "invalid"] {
        assert_eq!(tests[title].exclusion, Some(Exclusion::UnprovedRepeatCount));
    }
}

/// Fixture-provider identity must participate even when the callback only reads a fixture name.
#[test]
fn subsumption_fixture_provider_identity() {
    let source = include_str!("../../fixtures/duplicates/not-subsumed-different-fixtures.test.ts");
    assert_eq!(subsumption_claim_count(source, 2), 0);
    let same_provider = source.replace("pro('b'", "free('b'");
    assert_eq!(subsumption_claim_count(&same_provider, 2), 1);
}

/// Unknown row populations never anchor this rule, including identical sources and both APIs.
#[test]
fn subsumption_unknown_tables_are_refused() {
    let source = include_str!("../../fixtures/duplicates/not-subsumed-unresolved-tables.test.ts");
    assert_eq!(subsumption_claim_count(source, 3), 0);
    let tagged = "import {test,expect} from 'vitest'; test.each`n\n${1}`('a',({n})=>{expect(n).toBe(1)}); test.each`n\n${2}`('b',({n})=>{expect(n).toBe(1);expect(n).toBe(2)});";
    assert_eq!(subsumption_claim_count(tagged, 2), 0);
    for api in ["each", "for"] {
        let same_source = source
            .replace("loadB())", "loadA())")
            .replace("test.each", &format!("test.{api}"));
        assert_eq!(subsumption_claim_count(&same_source, 3), 0);
    }
}

/// Fully resolved rows retain manual comparisons while different conditions remain separate.
#[test]
fn subsumption_bound_rows_and_conditions() {
    let source = "import {test,expect} from 'vitest'; test.each([1])('a',()=>{expect(value).toBe(1)}); test('b',()=>{expect(value).toBe(1);expect(other).toBe(2)});";
    assert_eq!(subsumption_claim_count(source, 2), 1);
    let conditional = "import {test,expect} from 'vitest'; test.skipIf(first)('a',()=>{expect(value).toBe(1)});test.skipIf(second)('b',()=>{expect(value).toBe(1);expect(other).toBe(2)});";
    assert_eq!(subsumption_claim_count(conditional, 2), 0);
}

/// The owned source stays silent, and removing only its failure markers makes every pair fire.
#[test]
fn subsumption_refuses_expected_failure_in_either_direction() {
    let source = include_str!("../../fixtures/duplicates/not-subsumed-expected-failure.test.ts");
    assert_eq!(subsumption_claim_count(source, 10), 0);
    let plain = source
        .replace("test.fails(", "test(")
        .replace(", { fails: true }", "");
    assert_eq!(subsumption_claim_count(&plain, 10), 5);
}

/// Every spelling of an expected failure reaches the refusal; a one-edit plain twin fires.
#[test]
fn subsumption_expected_failure_spellings() {
    for (large, plain) in [
        ("test.fails.each([[1]])", "test.each([[1]])"),
        ("test.concurrent.fails", "test.concurrent"),
        ("my.fails", "my"),
    ] {
        let source = format!(
            "import {{test,expect}} from 'vitest'; const my = test.extend({{}}); \
             {}('a',()=>{{expect(value).toBe(1)}}); \
             {large}('b',()=>{{expect(value).toBe(1);expect(other).toBe(2)}});",
            large.split('.').next().unwrap()
        );
        assert_eq!(subsumption_claim_count(&source, 2), 0, "{large}");
        let twin = source.replace(large, plain);
        assert_eq!(subsumption_claim_count(&twin, 2), 1, "{plain}");
    }
    for suite in [
        "describe('o',{fails:true},()=>{describe('i',()=>{BODY})})",
        "describe.each([[1]])('o',{fails:true},()=>{BODY})",
    ] {
        let body = "test('a',()=>{expect(value).toBe(1)});\
                    test('b',()=>{expect(value).toBe(1);expect(other).toBe(2)});";
        let source = format!(
            "import {{test,describe,expect}} from 'vitest'; {}",
            suite.replace("BODY", body)
        );
        assert_eq!(subsumption_claim_count(&source, 2), 0, "{suite}");
        let twin = source.replace("fails:true", "fails:false");
        assert_eq!(subsumption_claim_count(&twin, 2), 1, "{suite}");
    }
}

/// Options that keep the expected outcome leave the pair comparable.
#[test]
fn subsumption_keeps_options_that_expect_to_pass() {
    for options in ["{ fails: false }", "{ retry: 2 }"] {
        let source = format!(
            "import {{test,expect}} from 'vitest'; test('a',()=>{{expect(value).toBe(1)}}); \
             test('b',{options},()=>{{expect(value).toBe(1);expect(other).toBe(2)}});"
        );
        assert_eq!(subsumption_claim_count(&source, 2), 1, "{options}");
    }
}

/// Computed callees and awaited assertions are not additional placeholder admissions.
#[test]
fn subsumption_placeholder_static_boundary() {
    for body in [
        "() => handlers[pending]()",
        "async () => await expect(true).toBe(true)",
    ] {
        let source = format!("import {{test,expect}} from 'vitest'; test('a', {body});");
        let corpus = corpora(&[("a.test.ts", &source)], &["a.test.ts"]).remove(0);
        assert_eq!(corpus.tests.len(), 1);
        assert!(corpus.tests[0].subsumption_key.is_some(), "{body}");
    }
}

/// Enables the opt-in rule consistently for owned-source outcome checks.
fn subsumption_config() -> crate::config::Config {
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

mod memory;

/// Panic recovery clears cached answers while preserving committed authority and charging it once.
#[test]
fn historical_source_authority_survives_cache_recovery() {
    use crate::lang::{SourceTree, Sources};
    use crate::memory::HeapBytes;
    let dir =
        crate::modes::tests::repository_with(&[("helper.ts", b"export function run(){return 1}")]);
    let root = dir.path().canonicalize().unwrap();
    let view = std::sync::Arc::new(crate::modes::RevisionFiles::load(&root, "HEAD", None).unwrap());
    let mut engine = Engine::with_sources(Sources::committed(view.clone()));
    assert_eq!(engine.memory_fields().modules, view.retained_bytes());
    let setting = Setting::vitest5(&root);
    let source="import {test,expect} from 'vitest'; import {run} from './helper'; test('a',()=>expect(run()).toBe(1));";
    let path = root.join("run.test.ts");
    engine.read(
        &path,
        "run.test.ts".as_ref(),
        source,
        setting,
        false,
        Vec::new(),
    );
    assert_eq!(engine.tests, 1);
    let first = engine.files[0].1[0].key;
    assert!(engine.files[0].1[0].exclusion.is_none());
    assert_eq!(
        engine.memory_fields().modules,
        engine.run.modules.heap_bytes() + view.retained_bytes()
    );
    std::fs::write(root.join("helper.ts"), "export function run(){return 2}").unwrap();
    engine.record(RecordRead {
        relative: "panic.test.ts".as_ref(),
        read: Err(Failure::Panicked),
        keep_sites: false,
        further: Vec::new(),
        confined: false,
        limit: None,
    });
    engine.read(
        &path,
        "run.test.ts".as_ref(),
        source,
        setting,
        false,
        Vec::new(),
    );
    assert_eq!(engine.tests, 2);
    assert_eq!(engine.files[1].1[0].key, first);
    view.ensure_readable().unwrap();
    let mut live = Engine::default();
    live.read(
        &path,
        "run.test.ts".as_ref(),
        source,
        setting,
        false,
        Vec::new(),
    );
    assert_eq!(live.tests, 1);
    assert_ne!(live.files[0].1[0].key, first);
}

/// Empty-table diagnostics use the normalizer's recorded row result, never a syntax guess; a suite
/// table proved empty is an empty table, and only another suite declaration is a container.
#[test]
fn empty_table_counts_require_proven_zero_rows() {
    for (declaration, empty, cases, containers) in [
        ("test.each([])('empty', n => expect(n).toBe(1));", 1, 0, 0),
        ("test.for([])('empty', n => expect(n).toBe(1));", 1, 0, 0),
        ("test.each([1, 2])('row', n => expect(n).toBe(1));", 0, 2, 0),
        (
            "test.each(unknownRows)('unknown', n => expect(n).toBe(1));",
            0,
            1,
            0,
        ),
        ("describe.each([])('empty %s', () => {});", 1, 0, 0),
        ("describe.each([1])('row %s', () => {});", 0, 0, 1),
        ("describe('plain', () => {});", 0, 0, 1),
    ] {
        let source = format!("import {{describe, test, expect}} from 'vitest'; {declaration}");
        let result = corpora(&[("a.test.ts", &source)], &["a.test.ts"]).remove(0);
        assert_eq!(result.tests.len(), cases, "{declaration}");
        assert_eq!(result.empty_tables, empty, "{declaration}");
        assert_eq!(result.containers, containers, "{declaration}");
    }
}

/// Nothing declared inside a suite table proved to have no rows registers, at any depth; a table
/// with rows, or one whose rows are unread, keeps its tests (counts as Vitest 5.0.5 collects them).
#[test]
fn a_suite_table_with_no_rows_registers_nothing_inside_it() {
    let control = "test('control', () => { expect(1).toBe(1); });";
    for (body, cases, containers) in [
        ("describe.each([])('s %s', () => { test('t', () => { expect(1).toBe(1); }); });", 1, 0),
        ("describe.for([])('s %s', () => { test('t', () => { expect(1).toBe(1); }); });", 1, 0),
        (
            "describe('outer', () => { describe.each([])('inner %s', () => { \
             test('t', () => { expect(1).toBe(1); }); }); });",
            1,
            1,
        ),
        (
            "describe.each([])('outer %s', () => { describe('inner', () => { \
             test('deep', () => { expect(1).toBe(1); }); }); });",
            1,
            0,
        ),
        (
            "describe.each(unknownRows)('s %s', () => { test('t', () => { expect(1).toBe(1); }); });",
            2,
            1,
        ),
        ("describe.each([])('s %s', () => { bench('b', () => {}); });", 1, 0),
    ] {
        let source =
            format!("import {{bench, describe, test, expect}} from 'vitest'; {body}\n{control}");
        let result = corpora(&[("a.test.ts", &source)], &["a.test.ts"]).remove(0);
        assert_eq!(result.tests.len(), cases, "{body}");
        assert_eq!(result.containers, containers, "{body}");
    }
}

/// A wrapper called inside a suite table with no rows is never called, so it leaves no
/// `registered-elsewhere` placeholder; with a row, the placeholder stays.
#[test]
fn a_wrapper_inside_an_empty_suite_table_leaves_no_placeholder() {
    let runner = "import { test, expect } from 'vitest';\n\
        export function run() { test('first', () => { expect(1).toBe(1); }); }\n";
    for (rows, cases) in [("[]", 1), ("[1]", 2)] {
        let source = format!(
            "import {{describe, test, expect}} from 'vitest'; import {{ run }} from './runner';\n\
             describe.each({rows})('s %s', () => {{ run(); }});\n\
             test('control', () => {{ expect(2).toBe(2); }});"
        );
        let result = corpora(
            &[("a.test.ts", &source), ("runner.ts", runner)],
            &["a.test.ts"],
        )
        .remove(0);
        assert_eq!(result.tests.len(), cases, "{rows}");
        assert_eq!(
            result
                .tests
                .iter()
                .filter(|case| case.exclusion == Some(Exclusion::RegisteredElsewhere))
                .count(),
            cases - 1,
            "{rows}"
        );
    }
}

/// A module no reader can parse, behind a helper two files import, marks both files' reads
/// partial: the helper is read again for each, not answered from its cache.
#[test]
fn an_unparsed_module_behind_a_shared_helper_reaches_every_importer() {
    let deep = format!(
        "export const x = {}1{};",
        "(".repeat(40_000),
        ")".repeat(40_000)
    );
    let helper = "import { x } from './deep';\nexport function register() { return x; }\n";
    let caller = "import { register } from './helper';\nregister();\n";
    let result = corpora(
        &[
            ("a.test.ts", caller),
            ("b.test.ts", caller),
            ("helper.ts", helper),
            ("deep.ts", &deep),
        ],
        &["a.test.ts", "b.test.ts"],
    );
    for corpus in &result {
        assert!(
            corpus
                .context_refusals
                .contains(&Exclusion::UnreadableImport),
            "{:?}",
            corpus.context_refusals
        );
    }
}

/// A confinement refusal travels with the module that traverses it: the module's analysis is
/// not cached, so every importer re-derives the refusal and marks its own read partial instead
/// of inheriting silence from a cache hit.
#[test]
fn a_confined_module_is_re_analyzed_per_file_so_every_importer_records_the_refusal() {
    let project = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(
        project.path().join("tsconfig.json"),
        format!(
            "{{ \"compilerOptions\": {{ \"paths\": {{ \"~/*\": [\"../{}/*\"] }} }} }}",
            outside.path().file_name().unwrap().to_str().unwrap()
        ),
    )
    .unwrap();
    std::fs::write(
        outside.path().join("helper.ts"),
        "export const check = (v: string) => v;\n",
    )
    .unwrap();
    let module = "import { check } from '~/helper';\nexport const use = (v: string) => check(v);\n";
    let importer = "import { test, expect } from 'vitest';\nimport { use } from './m';\ntest('importer', () => { expect(use('x')).toBe('x'); });\n";
    std::fs::write(project.path().join("m.ts"), module).unwrap();
    std::fs::write(project.path().join("a.test.ts"), importer).unwrap();
    std::fs::write(project.path().join("b.test.ts"), importer).unwrap();

    let mut engine = Engine::default();
    for name in ["a.test.ts", "b.test.ts"] {
        let source = std::fs::read_to_string(project.path().join(name)).unwrap();
        let (entry, partial) = engine.read(
            &project.path().join(name),
            std::path::Path::new(name),
            &source,
            Setting::vitest5(project.path()),
            false,
            Vec::new(),
        );
        let entry = entry.expect(name);
        assert!(
            partial,
            "{name}: the confined import must mark the read partial"
        );
        assert_eq!(entry.reason, ExclusionReason::ImportOutsideRoot, "{name}");
        assert!(
            entry.detail.contains("outside the analysis root"),
            "{entry:?}"
        );
    }
}

/// The current dialect on Vitest 5, without globals or benchmarks, for the record tests.
fn record_setting(root: &Path) -> Setting<'_> {
    Setting {
        dialect: crate::framework::current().dialect(),
        globals: false,
        root,
        benchmarks: false,
        formatting: crate::framework::Formatting::Vitest5,
        compare_suite_rows: true,
    }
}

/// Diagnostic row views reflect actual owned bodies and leave findings and populations intact.
#[test]
fn optional_record_views_preserve_rows_and_charge_their_owned_storage() {
    use crate::memory::HeapBytes;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rows.test.ts");
    let source = "import { test, expect } from 'vitest'; test.each([1, 1, 2])('row', value => expect(value).toBeGreaterThan(0));";
    let setting = record_setting(dir.path());
    let mut ordinary = Engine::default();
    let mut instrumented = Engine::default();
    ordinary.read(
        &path,
        Path::new("rows.test.ts"),
        source,
        setting,
        false,
        vec![],
    );
    instrumented.read(
        &path,
        Path::new("rows.test.ts"),
        source,
        setting,
        true,
        vec![],
    );
    assert_eq!(ordinary.tests, 3);
    assert_eq!(instrumented.tests, 3);
    assert!(instrumented.heap_bytes() > ordinary.heap_bytes());
    let plain = ordinary.take_files();
    let files = instrumented.take_files();
    assert_eq!(files[0].1.len(), 3);
    let rows = &files[0].1;
    let a = rows[0].views.as_ref().unwrap();
    let b = rows[1].views.as_ref().unwrap();
    let c = rows[2].views.as_ref().unwrap();
    assert_eq!(a.body, b.body);
    assert_ne!(a.body, c.body);
    assert_eq!(a.shape, c.shape);
    assert!(a.shape.is_some());
    assert!(plain[0].1.iter().all(|case| case.views.is_none()));
    let config =
        crate::config::Config::load(dir.path(), crate::config::ConfigOverrides::default()).unwrap();
    let off =
        crate::rules::run_with_hooks(&plain, ordinary.suites(), ordinary.hooks(), &config, &[]);
    let on = crate::rules::run_with_hooks(
        &files,
        instrumented.suites(),
        instrumented.hooks(),
        &config,
        &[],
    );
    assert!(on
        .findings
        .iter()
        .any(|finding| finding.rule == crate::model::Rule::DuplicateEachRow));
    assert_eq!(
        serde_json::to_value(off.findings).unwrap(),
        serde_json::to_value(on.findings).unwrap()
    );
}

/// Known idempotent hook proofs reach records; an unread callback still carries no invented view.
#[test]
fn optional_hook_records_read_proved_chains_and_withhold_unread_callbacks() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hooks.test.ts");
    let setting = record_setting(dir.path());
    let mut engine = Engine::default();
    let source = "import { beforeEach, describe, test, expect } from 'vitest'; let cell = 1; beforeEach(() => { cell = 0; }); describe('nested', () => { beforeEach(() => { cell = 0; }); test('reads', () => expect(cell).toBe(0)); });";
    engine.read(
        &path,
        Path::new("hooks.test.ts"),
        source,
        setting,
        true,
        vec![],
    );
    assert_eq!(engine.tests, 1);
    let hooks = engine.take_diagnostic_hooks();
    assert_eq!(hooks.len(), 2);
    assert!(hooks.iter().all(|(_, hook)| hook.effect_key.is_some()));
    assert_eq!(hooks[0].1.effect_key, hooks[1].1.effect_key);
    let mut unknown = Engine::default();
    unknown.read(
        &path,
        Path::new("hooks.test.ts"),
        "import { beforeEach, test } from 'vitest'; beforeEach(missing); test('empty', () => {});",
        setting,
        true,
        vec![],
    );
    assert_eq!(unknown.tests, 1);
    let hooks = unknown.take_diagnostic_hooks();
    assert_eq!(hooks.len(), 1);
    assert!(hooks[0].1.views.is_none());
    assert!(hooks[0].1.effect_key.is_none());
}

/// A suite prefix is read from the inventory's provenance, not the import's spelling: rows under
/// a suite imported through a re-export of the API are compared exactly as a direct import, while
/// rows under a user wrapper keep their scope withheld and no claim is manufactured.
#[test]
fn row_claims_follow_the_inventoried_provenance_not_the_import_spelling() {
    let caller = "import { describe, test, expect } from './u'
describe('s', () => {
  test.each([1, 1])('row %i', (n) => { expect(n).toBe(1) })
})
";
    let reexport = "export * from 'vitest'";
    let api_corpus =
        corpora(&[("u.ts", reexport), ("a.test.ts", caller)], &["a.test.ts"]).remove(0);
    assert_eq!(api_corpus.tests.len(), 2);
    assert!(api_corpus.tests.iter().all(|case| case.exclusion.is_none()));
    let outcome = owned_findings("a.test.ts", api_corpus);
    assert_eq!(outcome.findings.len(), 1, "{outcome:?}");
    assert_eq!(
        outcome.findings[0].rule,
        crate::model::Rule::DuplicateEachRow
    );

    let wrapper = "import { describe as d } from 'vitest'
export const describe = (name: string, fn: () => void) => d(name, fn)
export * from 'vitest'
";
    let wrapper_corpus =
        corpora(&[("u.ts", wrapper), ("a.test.ts", caller)], &["a.test.ts"]).remove(0);
    assert_eq!(wrapper_corpus.tests.len(), 3);
    assert!(wrapper_corpus
        .tests
        .iter()
        .all(|case| case.exclusion.is_some()));
    assert!(owned_findings("a.test.ts", wrapper_corpus)
        .findings
        .is_empty());

    // The whole-suite claim reads the same provenance.
    let copies = "import { describe, test, expect } from './u'
describe('same', () => { test('child', () => { expect(1).toBe(1) }) })
describe('same', () => { test('child', () => { expect(1).toBe(1) }) })
";
    let suites = |helper: &str, tests: usize| {
        let corpus = corpora(&[("u.ts", helper), ("a.test.ts", copies)], &["a.test.ts"]).remove(0);
        assert_eq!(corpus.tests.len(), tests);
        owned_findings("a.test.ts", corpus)
            .findings
            .iter()
            .filter(|finding| finding.rule == crate::model::Rule::DuplicateSuite)
            .count()
    };
    assert_eq!(suites(reexport, 2), 1);
    assert_eq!(suites(wrapper, 4), 0);
}

/// An object row's fields are read one property at a time: an unreadable value leaves only its
/// own field unknown, the last of a duplicated key decides, and a spread refuses every field. A
/// whole-row read that spent its budget leaves the per-property read its own.
#[test]
fn row_titles_read_object_fields_one_property_at_a_time() {
    let source = format!(
        "{HEADER}const make = () => 1;\n\
         describe('s', () => {{\n\
         test.each([{{ name: 'kept', other: make() }}])('$name', () => {{}});\n\
         test.each([{{ name: 'kept', other: make() }}])('$other', () => {{}});\n\
         test.each([{{ name: 'first', name: make() }}])('$name', () => {{}});\n\
         test.each([{{ name: make(), name: 'last' }}])('$name', () => {{}});\n\
         const base = {{ name: 'base' }};\n\
         test.each([{{ ...base, name: 'spread' }}])('$name', () => {{}});\n\
         test.each([{{ name: 'spent', data: [{literals}], other: make() }}])('$name', () => {{}});\n\
         }});\n",
        literals = vec!["0"; 252].join(", ")
    );
    let corpus = corpora(&[("a.test.ts", &source)], &["a.test.ts"]).remove(0);
    let shown: Vec<Option<String>> = corpus
        .tests
        .into_iter()
        .map(|test| test.full_title)
        .collect();
    let shown: Vec<&str> = shown
        .iter()
        .map(|title| title.as_deref().unwrap_or(""))
        .collect();
    assert_eq!(
        shown,
        [
            "s > kept",
            "s > $other",
            "s > $name",
            "s > last",
            "s > $name",
            "s > spent"
        ]
    );
}
