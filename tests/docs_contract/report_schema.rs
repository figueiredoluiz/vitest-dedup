//! Existing report schema contracts, sharing the original fixtures.
use super::*;

#[test]
fn json_schema_field_lists_match_the_documented_example_at_every_nesting_level() {
    let doc = extract_doc_json_example(JSON_REPORTER_SOURCE, "src/reporters/json.rs");

    let doc_top_level = sorted_object_keys(&doc, "the doc example's top level");
    let doc_finding = &doc["findings"][0];
    let doc_finding_keys = sorted_object_keys(doc_finding, "the doc example's finding object");
    let doc_location = &doc_finding["locations"][0];
    let doc_location_keys = sorted_object_keys(doc_location, "the doc example's location object");

    let mut buffer = Vec::new();
    JsonReporter::new()
        .write_report(&sample_analysis_result(), &mut buffer)
        .unwrap();
    let real: serde_json::Value = serde_json::from_slice(&buffer).unwrap();

    assert_eq!(
        doc_top_level,
        sorted_object_keys(&real, "a real report"),
        "src/reporters/json.rs's doc comment and its real output disagree about the report's \
         top-level fields"
    );
    assert_eq!(
        doc_finding_keys,
        sorted_object_keys(&real["findings"][0], "a real finding"),
        "src/reporters/json.rs's doc comment and its real output disagree about a finding \
         object's fields (this is the level at which `inert` was previously omitted from the \
         documented example)"
    );
    assert_eq!(
        doc_location_keys,
        sorted_object_keys(&real["findings"][0]["locations"][0], "a real location"),
        "src/reporters/json.rs's doc comment and its real output disagree about a location \
         object's fields"
    );
}
