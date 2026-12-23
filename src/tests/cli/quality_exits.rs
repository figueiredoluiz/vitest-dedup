//! quality exits CLI unit contracts.
use super::*;

/// Regression fixture for CLI reporting: a finding-free zero-test run is an operational error.
#[test]
fn nothing_analyzed_is_always_an_operational_error() {
    let config = config_with_threshold(0);
    let result = AnalysisResult::default();
    assert_eq!(
        final_exit_code(None, None, &result, &config),
        ExitCode::OperationalError
    );
}

/// Regression fixture for CLI reporting: zero executable tests preserve real quality
/// failures.
#[test]
fn zero_executable_tests_preserve_real_quality_failures() {
    let strict_config = config_with_threshold(0);
    let suite_error = AnalysisResult {
        had_error_finding: true,
        incomplete_causes: IncompleteCauses {
            nothing_read: true,
            ..IncompleteCauses::default()
        },
        ..AnalysisResult::default()
    };
    for (mode, expected) in [
        (None, ExitCode::QualityGateFailed),
        (Some(FailOnIncomplete::Any), ExitCode::OperationalError),
        (Some(FailOnIncomplete::Reads), ExitCode::OperationalError),
        (Some(FailOnIncomplete::Limits), ExitCode::QualityGateFailed),
    ] {
        assert_eq!(
            final_exit_code(mode, None, &suite_error, &strict_config),
            expected,
            "strict mode: {mode:?}"
        );
    }

    let permissive_config = config_with_threshold(100);
    let new_suite_finding = AnalysisResult {
        modes: vitest_dedup::model::ModeSummary {
            baseline_applied: true,
            new_findings: 1,
            ..vitest_dedup::model::ModeSummary::default()
        },
        ..AnalysisResult::default()
    };
    assert_eq!(
        final_exit_code(None, Some(0), &new_suite_finding, &permissive_config),
        ExitCode::QualityGateFailed
    );
}

/// Without `--fail-on-incomplete`, an incomplete run still falls through to the ordinary
/// quality-gate decision -- the flag only changes behavior when it is actually passed.
#[test]
fn incomplete_without_the_flag_falls_through_to_the_quality_gate() {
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
        final_exit_code(None, None, &result, &config),
        analysis::exit_code(&result, &config)
    );
}

/// `--fail-on-incomplete` on a complete run must not itself force a failure -- it only
/// upgrades an already-incomplete run's severity, never invents incompleteness.
#[test]
fn fail_on_incomplete_is_a_no_op_on_a_complete_run() {
    let config = config_with_threshold(0);
    let result = AnalysisResult {
        tests_analyzed: 1,
        ..AnalysisResult::default()
    };
    assert_eq!(
        final_exit_code(Some(FailOnIncomplete::Any), None, &result, &config),
        ExitCode::Success
    );
}

#[test]
fn impossible_flag_combinations_are_rejected_by_the_grammar() {
    for arguments in [
        // Nothing to rewrite.
        vec!["--update-baseline"],
        // Nothing to compare against.
        vec!["--fail-on-new", "0"],
    ] {
        assert!(
            ParsedArgs::parse_from(
                std::iter::once("vitest-dedup").chain(arguments.iter().copied())
            )
            .is_err(),
            "{arguments:?} must be rejected"
        );
    }
    // A baseline written from a changed-files run would record only the slice that run
    // happened to report, silently accepting everything it never looked at.
    assert!(ParsedArgs::parse_from([
        "vitest-dedup",
        "--baseline",
        "b.json",
        "--update-baseline",
        "--changed-since",
        "HEAD",
    ])
    .is_err());
    assert!(ParsedArgs::parse_from([
        "vitest-dedup",
        "--baseline",
        "b.json",
        "--update-baseline",
        "--fail-on-new",
        "0",
    ])
    .is_err());
}

/// `--fail-on-new` is a quality-gate failure, not an operational one: the analyzer ran fine.
#[test]
fn fail_on_new_maps_to_the_quality_gate_exit_code() {
    let config = config_with_threshold(100);
    let result = AnalysisResult {
        tests_analyzed: 1,
        modes: vitest_dedup::model::ModeSummary {
            baseline_applied: true,
            baselined: 3,
            new_findings: 2,
            ..vitest_dedup::model::ModeSummary::default()
        },
        ..AnalysisResult::default()
    };
    assert_eq!(
        final_exit_code(Some(FailOnIncomplete::Any), Some(1), &result, &config),
        ExitCode::QualityGateFailed
    );
    assert_eq!(
        final_exit_code(Some(FailOnIncomplete::Any), Some(2), &result, &config),
        ExitCode::Success,
        "the limit is `more than N`, so N new findings passes"
    );
    assert_eq!(
        final_exit_code(Some(FailOnIncomplete::Any), None, &result, &config),
        ExitCode::Success
    );
    // An incomplete run under `--fail-on-incomplete` still outranks it: "the analyzer could
    // not see everything" is a different failure from "you added duplicate tests".
    let degraded = AnalysisResult {
        incomplete_causes: IncompleteCauses {
            pair_budget_exhausted: true,
            ..IncompleteCauses::default()
        },
        ..result.clone()
    };
    assert_eq!(
        final_exit_code(Some(FailOnIncomplete::Any), Some(1), &degraded, &config),
        ExitCode::OperationalError
    );
}
