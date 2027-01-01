//! Regression controls for table cutoffs.
use super::*;

/// A partially traced table must still cover a standalone declaration matching its missing row.
#[test]
pub(super) fn partial_table_keeps_its_covered_parameterization_cases() {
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
