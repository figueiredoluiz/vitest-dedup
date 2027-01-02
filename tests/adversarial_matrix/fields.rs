//! Structured reporter field coverage for the adversarial matrix.
use super::*;

/// Every advertised reporter has a real extraction route used by the matrix above.
pub(super) fn reporter_fields(
    kind: ReporterKind,
    output: &NonStderrOutputs,
    cell: &Cell<'_>,
) -> Vec<String> {
    let value: serde_json::Value = match kind {
        ReporterKind::Terminal => return vec![output.terminal_stdout.clone()],
        ReporterKind::Jsonl => parse_single_finding_jsonl(&output.jsonl_stdout),
        ReporterKind::Json => serde_json::from_str(&output.json_file).unwrap(),
        ReporterKind::Html => serde_json::from_str(html_island_text(&output.html_file)).unwrap(),
        ReporterKind::Sarif => serde_json::from_str(&output.sarif_file).unwrap(),
    };
    assert_all_sanitized(&value, cell.hazard);
    match kind {
        ReporterKind::Terminal => unreachable!("returned before structured parsing"),
        ReporterKind::Jsonl => extract_fields_flat(&value, cell.site),
        ReporterKind::Json | ReporterKind::Html => {
            assert_eq!(value["findings"].as_array().unwrap().len(), 1);
            extract_fields_flat(&value["findings"][0], cell.site)
        }
        ReporterKind::Sarif => extract_fields_sarif(&value, cell.site),
    }
}
