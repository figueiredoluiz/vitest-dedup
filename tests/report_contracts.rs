//! Reporter contracts retain neighbours, document nested records and keep HTML inert.
use clap::ValueEnum;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use vitest_dedup::cli::ReporterKind;
use vitest_dedup::model::{AnalysisResult, Finding, Location, Position, Rule, Severity, Span};
use vitest_dedup::reporters::{
    HtmlReporter, JsonReporter, JsonlReporter, Reporter, TerminalReporter,
};

/// Two located participants make every report consumer exercise real finding fields.
fn analysis(text: &str, path: &str) -> AnalysisResult {
    let location = |line| Location {
        path: PathBuf::from(path),
        span: Span {
            start: Position { line, column: 1 },
            end: Position { line, column: 6 },
            start_byte: 0,
            end_byte: 5,
        },
    };
    AnalysisResult {
        tests_analyzed: 2,
        eligible_cases: 2,
        files_analyzed: 1,
        findings: vec![Finding {
            rule: Rule::DuplicateTest,
            severity: Severity::Error,
            message: text.into(),
            locations: vec![location(1), location(2)],
            titles: vec![text.into(), text.into()],
            registration_files: Vec::new(),
            inert: vec![false, false],
            baselined: false,
            covers: None,
            cases: Vec::new(),
        }],
        ..AnalysisResult::default()
    }
}

/// Render through the public reporter interface, with no terminal or file-system state.
fn render(reporter: &dyn Reporter, result: &AnalysisResult) -> String {
    let mut bytes = Vec::new();
    reporter.write_report(result, &mut bytes).unwrap();
    String::from_utf8(bytes).unwrap()
}

#[test]
fn sanitization_preserves_both_participants_messages_and_path_neighbours() {
    let result = analysis("left\u{202e}right", "src/a\u{202e}b.test.ts");
    let json: Value = serde_json::from_str(&render(&JsonReporter::new(), &result)).unwrap();
    assert_eq!(json["testsAnalyzed"], 2);
    assert_eq!(json["findings"].as_array().unwrap().len(), 1);
    assert_eq!(json["findings"][0]["message"], "leftright");
    assert_eq!(
        json["findings"][0]["titles"],
        serde_json::json!(["leftright", "leftright"])
    );
    for location in json["findings"][0]["locations"].as_array().unwrap() {
        assert_eq!(location["path"], "src/ab.test.ts");
    }
    let stream = render(&JsonlReporter::new(), &result);
    let records: Vec<Value> = stream
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(records.len(), 2);
    assert_eq!(records[0]["type"], "finding");
    assert_eq!(records[1]["type"], "summary");
    assert_eq!(records[1]["testsAnalyzed"], 2);
    assert_eq!(records[1]["filesAnalyzed"], 1);
    assert_eq!(records[1]["incomplete"], false);
    assert_eq!(records[0]["titles"], json["findings"][0]["titles"]);
    assert_eq!(records[0]["locations"], json["findings"][0]["locations"]);
    let terminal = render(&TerminalReporter::new(), &result);
    assert!(terminal.contains("leftright"), "{terminal}");
    assert!(terminal.contains("src/ab.test.ts"), "{terminal}");
    assert!(!terminal.contains('\u{202e}'));
}

#[test]
fn html_substitutes_template_tokens_once_and_keeps_a_valid_data_island() {
    let tokens = "{{SUMMARY_LINE}} {{INCOMPLETE_BANNER}} {{RULE_TOTALS}} {{RULE_OPTIONS}} {{FINDINGS_BODY}} {{REPORT_JSON}}";
    let result = analysis(tokens, "a.test.ts");
    let html = render(&HtmlReporter::new(), &result);
    let island = html
        .split_once(r#"<script type="application/json" id="report-data">"#)
        .unwrap()
        .1
        .split_once("</script>")
        .unwrap()
        .0;
    let data: Value = serde_json::from_str(island).unwrap();
    assert_eq!(data["testsAnalyzed"], 2);
    assert_eq!(data["findings"].as_array().unwrap().len(), 1);
    assert_eq!(data["findings"][0]["titles"][0], tokens);
    assert!(
        html.matches(tokens).count() >= 2,
        "visible title and data both retain literal tokens"
    );
}

#[test]
fn nonempty_html_never_activates_repository_external_resources() {
    let result = analysis("<img src='https://example.invalid/owned'>", "a.test.ts");
    let reporter = HtmlReporter::with_sources(BTreeMap::from([(
        PathBuf::from("a.test.ts"),
        "Q<&Z>".into(),
    )]));
    let html = render(&reporter, &result);
    let snippet = "<pre><code>Q&lt;&amp;Z&gt;</code></pre>";
    assert_eq!(
        html.matches(snippet).count(),
        2,
        "both retained source payloads"
    );
    let without_sources = render(&HtmlReporter::new(), &result);
    assert!(!without_sources.contains(snippet));
    assert!(html.contains("&lt;img"));
    for active in [
        "<img ",
        "<iframe",
        "<form ",
        "<link ",
        "<script src=",
        "@import",
        "url(",
    ] {
        assert!(
            !html.contains(active),
            "active external-resource surface: {active}"
        );
    }
}

/// Every documented object/array example must have exactly the current public keys.
fn compare_keys(documented: &Value, actual: &Value, path: &str) {
    match documented {
        Value::Object(object) => {
            let mut expected: BTreeSet<_> = object.keys().cloned().collect();
            if path == "report.findings[]" {
                expected.insert("registrationFiles".into());
            }
            let measured: BTreeSet<_> = actual.as_object().expect(path).keys().cloned().collect();
            assert_eq!(expected, measured, "{path}");
            for (key, value) in object {
                compare_keys(value, &actual[key], &format!("{path}.{key}"));
            }
        }
        Value::Array(values) => {
            if let Some(value) = values.first() {
                compare_keys(
                    value,
                    actual.as_array().expect(path).first().expect(path),
                    &format!("{path}[]"),
                );
            }
        }
        _ => {}
    }
}

#[test]
fn nested_documented_report_objects_match_real_nonempty_records() {
    let source = include_str!("../src/reporters/json.rs");
    let comment = source
        .lines()
        .filter_map(|line| line.strip_prefix("//! "))
        .collect::<Vec<_>>()
        .join("\n");
    let example = comment
        .split_once("```json\n")
        .unwrap()
        .1
        .split_once("```")
        .unwrap()
        .0;
    let documented: Value = serde_json::from_str(example).unwrap();
    let mut result = analysis("owned pair", "a.test.ts");
    result.findings[0].registration_files = vec![vec![PathBuf::from("caller.test.ts")]; 2];
    let mut collector = vitest_dedup::exclusions::ExclusionCollector::default();
    collector.record(vitest_dedup::exclusions::unparsed_file(
        "bad.test.ts".into(),
        vitest_dedup::model::ExclusionReason::ParseError,
        "owned parse error",
    ));
    (result.excluded_files, result.exclusions) = collector.finish();
    let actual: Value = serde_json::from_str(&render(&JsonReporter::new(), &result)).unwrap();
    compare_keys(&documented, &actual, "report");
    assert_eq!(
        actual["findings"][0]["registrationFiles"],
        serde_json::json!([["caller.test.ts"], ["caller.test.ts"]])
    );
}

#[test]
fn reporter_documentation_lists_every_cli_reporter_and_only_cli_reporters() {
    let document = include_str!("../docs/reports.md");
    let actual: BTreeSet<_> = ReporterKind::value_variants()
        .iter()
        .map(|kind| kind.to_possible_value().unwrap().get_name().to_owned())
        .collect();
    let documented: BTreeSet<_> = document
        .lines()
        .filter(|line| line.starts_with("| `"))
        .filter_map(|line| line.split('`').nth(1))
        .map(str::to_owned)
        .collect();
    assert_eq!(documented, actual);
}

#[test]
fn stdout_reporter_has_no_hidden_cwd_relative_file_output() {
    for reporter in ["terminal", "jsonl"] {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(
            directory.path().join("a.test.ts"),
            "import {test,expect} from 'vitest'; test('a',()=>expect(1).toBe(1));",
        )
        .unwrap();
        let output = assert_cmd::Command::cargo_bin("vitest-dedup")
            .unwrap()
            .current_dir(directory.path())
            .arg(".")
            .args(["--reporters", reporter])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(0));
        assert!(!output.stdout.is_empty());
        assert!(!directory.path().join("reports").exists());
    }
}

/// The public display cap does not hide an error that arrives beyond the last visible finding.
#[test]
fn the_real_display_cap_retains_gate_inputs_from_an_omitted_error() {
    use vitest_dedup::analysis::{finish_findings, RunModes, MAX_FINDINGS};
    use vitest_dedup::model::IncompleteCauses;
    assert_eq!(MAX_FINDINGS, 10_000);
    let mut warning = analysis("warning", "a.test.ts").findings.remove(0);
    warning.severity = Severity::Warning;
    for excess in [0, 1] {
        let mut findings = vec![warning.clone(); MAX_FINDINGS + excess];
        if excess == 1 {
            findings.last_mut().unwrap().severity = Severity::Error;
        }
        let finished = finish_findings(findings, IncompleteCauses::default(), RunModes::default());
        assert_eq!(finished.findings.len(), MAX_FINDINGS);
        assert_eq!(finished.causes.findings_truncated, excess);
        assert_eq!(finished.had_error_finding, excess == 1);
        assert_eq!(finished.findings[0].severity, Severity::Warning);
        assert_eq!(
            finished.findings.last().unwrap().severity,
            Severity::Warning
        );
    }
}

/// A no-rate error uses the recorded strict gate; nonzero thresholds use the rate alone.
#[test]
fn the_strict_error_gate_and_inclusive_rate_boundary_are_independent() {
    use vitest_dedup::analysis::exit_code;
    use vitest_dedup::cli::ExitCode;
    use vitest_dedup::config::{Config, ConfigOverrides};
    let directory = tempfile::tempdir().unwrap();
    let mut config = Config::load(directory.path(), ConfigOverrides::default()).unwrap();
    let mut result = AnalysisResult::default();
    assert_eq!(exit_code(&result, &config), ExitCode::Success);
    result.had_error_finding = true;
    assert_eq!(exit_code(&result, &config), ExitCode::QualityGateFailed);
    config.threshold = 1;
    assert_eq!(exit_code(&result, &config), ExitCode::Success);
    result.had_error_finding = false;
    result.eligible_cases = 10;
    result.error_cases = 2;
    for (threshold, expected) in [
        (19, ExitCode::QualityGateFailed),
        (20, ExitCode::Success),
        (21, ExitCode::Success),
    ] {
        config.threshold = threshold;
        assert_eq!(exit_code(&result, &config), expected, "{threshold}");
    }
}
