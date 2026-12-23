//! incomplete modes CLI unit contracts.
use super::*;

/// Regression fixture for CLI reporting: fail on incomplete reads ignores limit causes.
#[test]
fn fail_on_incomplete_reads_ignores_limit_causes() {
    let config = config_with_threshold(0);
    let limits_only = AnalysisResult {
        tests_analyzed: 1,
        incomplete_causes: IncompleteCauses {
            pair_budget_exhausted: true,
            findings_truncated: 3,
            ..IncompleteCauses::default()
        },
        ..AnalysisResult::default()
    };
    assert_eq!(
        final_exit_code(Some(FailOnIncomplete::Reads), None, &limits_only, &config),
        analysis::exit_code(&limits_only, &config),
        "a limits-only cause is not a read failure"
    );
    let reads_only = AnalysisResult {
        tests_analyzed: 1,
        incomplete_causes: IncompleteCauses {
            files_unreadable: 12,
            ..IncompleteCauses::default()
        },
        ..AnalysisResult::default()
    };
    assert_eq!(
        final_exit_code(Some(FailOnIncomplete::Reads), None, &reads_only, &config),
        ExitCode::OperationalError,
        "twelve unreadable files is exactly what =reads exists to gate"
    );
}

/// Binding-limited comparisons fail only the strict modes that count analyzer limits.
#[test]
fn binding_limit_respects_the_selected_incompleteness_mode() {
    let config = config_with_threshold(0);
    let result = AnalysisResult {
        tests_analyzed: 2,
        incomplete_causes: IncompleteCauses {
            binding_scan_exhausted: true,
            ..Default::default()
        },
        ..Default::default()
    };
    for mode in [None, Some(FailOnIncomplete::Reads)] {
        assert_eq!(
            final_exit_code(mode, None, &result, &config),
            analysis::exit_code(&result, &config)
        );
    }
    for mode in [FailOnIncomplete::Any, FailOnIncomplete::Limits] {
        assert_eq!(
            final_exit_code(Some(mode), None, &result, &config),
            ExitCode::OperationalError
        );
    }
}

/// Unverified table rows fail every strict mode; the advisory default still reports findings.
#[test]
fn table_limit_rejects_both_reads_and_limits() {
    let config = config_with_threshold(0);
    let result = AnalysisResult {
        tests_analyzed: 2,
        incomplete_causes: IncompleteCauses {
            table_expansion_exhausted: true,
            ..Default::default()
        },
        ..Default::default()
    };
    for mode in [
        FailOnIncomplete::Reads,
        FailOnIncomplete::Limits,
        FailOnIncomplete::Any,
    ] {
        assert_eq!(
            final_exit_code(Some(mode), None, &result, &config),
            ExitCode::OperationalError
        );
    }
    assert_eq!(
        final_exit_code(None, None, &result, &config),
        analysis::exit_code(&result, &config)
    );
}

/// C10: `=limits` is the mirror -- read-side degradation must not trip it.
#[test]
fn fail_on_incomplete_limits_ignores_read_causes() {
    let config = config_with_threshold(0);
    let reads_only = AnalysisResult {
        tests_analyzed: 1,
        incomplete_causes: IncompleteCauses {
            files_unreadable: 12,
            unresolved_contexts: 40,
            ..IncompleteCauses::default()
        },
        ..AnalysisResult::default()
    };
    assert_eq!(
        final_exit_code(Some(FailOnIncomplete::Limits), None, &reads_only, &config),
        analysis::exit_code(&reads_only, &config),
    );
    let limits_only = AnalysisResult {
        tests_analyzed: 1,
        incomplete_causes: IncompleteCauses {
            hook_scan_exhausted: true,
            ..IncompleteCauses::default()
        },
        ..AnalysisResult::default()
    };
    assert_eq!(
        final_exit_code(Some(FailOnIncomplete::Limits), None, &limits_only, &config),
        ExitCode::OperationalError,
    );
}

/// Regression fixture for CLI reporting: fail on incomplete returns operational error not
/// quality gate failed.
#[test]
fn fail_on_incomplete_returns_operational_error_not_quality_gate_failed() {
    let config = config_with_threshold(0);
    let result = AnalysisResult {
        tests_analyzed: 1,
        incomplete_causes: IncompleteCauses {
            pair_budget_exhausted: true,
            ..IncompleteCauses::default()
        },
        ..AnalysisResult::default()
    };
    assert_eq!(
        final_exit_code(Some(FailOnIncomplete::Any), None, &result, &config),
        ExitCode::OperationalError
    );
}
