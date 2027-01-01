//! Regression controls for table cutoffs.
use super::*;

/// Sibling declarations share the frame budget; refusing a suite-only proof is also visible.
#[test]
pub(super) fn suite_frames_share_a_file_allowance() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("suites.test.ts");
    let source = include_str!("../../../../fixtures/oracle/table-row-allowance/suites.test.ts");
    fs::write(&path, source).unwrap();
    let mut run = Run::default();
    let parsed = crate::lang::parse_project(&path, source, &run.sources, root.path()).unwrap();
    let setting = Setting::vitest5(root.path());
    for (remaining, count, excluded, suite_refused) in
        [(2, 5, 1, false), (4, 6, 0, true), (6, 6, 0, false)]
    {
        run.tables.suite_rows_used =
            super::super::super::table_frames::MAX_FILE_SUITE_FRAMES - remaining;
        let corpus = super::super::super::read_parsed(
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
pub(super) fn table_cutoffs_select_limits_independently_of_read_errors() {
    let root = tempfile::tempdir().unwrap();
    for (name, source, suite_only) in [
        (
            "rows.test.ts",
            include_str!("../../../../fixtures/oracle/table-row-allowance/rows.test.ts"),
            false,
        ),
        (
            "suites.test.ts",
            include_str!("../../../../fixtures/oracle/table-row-allowance/suites.test.ts"),
            true,
        ),
    ] {
        let path = root.path().join(name);
        fs::write(&path, source).unwrap();
        let mut run = Run::default();
        if suite_only {
            run.tables.suite_rows_used =
                super::super::super::table_frames::MAX_FILE_SUITE_FRAMES - 4;
        } else {
            run.tables.cases_used = super::super::super::MAX_TABLE_CASES_PER_FILE - 2;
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
pub(super) fn omitted_table_cases_keep_their_known_gate_population() {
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
            run.tables.cases_used = super::super::super::MAX_TABLE_CASES_PER_FILE;
            run.tables.suite_rows_used = super::super::super::table_frames::MAX_FILE_SUITE_FRAMES - frames_left;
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
pub(super) fn capped_tables_keep_their_registration_read_failures() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("mixed.test.ts");
    let source = include_str!("../../../../tests/fixtures/table-allowance/mixed.test.ts");
    fs::write(&path, source).unwrap();
    for remaining in [6, 0] {
        let mut run = Run::default();
        run.tables.cases_used = super::super::super::MAX_TABLE_CASES_PER_FILE - remaining;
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
pub(super) fn omitted_title_operands_preserve_independent_read_failures() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("title-operands.test.ts");
    let source = include_str!("../../../../tests/fixtures/table-allowance/title-operands.test.ts");
    fs::write(&path, source).unwrap();
    for remaining in [32, 0] {
        let mut run = Run::default();
        run.tables.suite_rows_used =
            super::super::super::table_frames::MAX_FILE_SUITE_FRAMES - remaining;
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
pub(super) fn tagged_callback_refusals_survive_the_case_limit() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("tagged-callback.test.ts");
    let source = include_str!("../../../../tests/fixtures/table-allowance/tagged-callback.test.ts");
    fs::write(&path, source).unwrap();
    for remaining in [5, 0] {
        let mut run = Run::default();
        run.tables.cases_used = super::super::super::MAX_TABLE_CASES_PER_FILE - remaining;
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
