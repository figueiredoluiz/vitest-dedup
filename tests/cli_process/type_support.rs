//! type support for the process-level CLI contracts.
use super::*;

// =========================================================================================
// `--emit-test-fingerprints`, end to end through the real binary.
//
// The records exist so a consumer can check a claim about tests that appear in NO finding --
// which is what every `rule=none` negative fixture's participants are
// (`scripts/check/check-fixture-isolation.mjs`). The assertions below are therefore about
// what the analyzer saw, not about what it reported: two tests differing only in a literal
// must share `structural` and differ in `alpha`; two differing only in a `beforeEach` must
// share both and differ in `contextKey`. A record kind that could not distinguish those two
// cases would leave the gate exactly where it is today.
// =========================================================================================

/// The plain string-mapping declaration the identical-duplicate and whitespace fixtures
/// both open with -- the control both compare their variation against.
pub(super) const STRING_MAPPING_TEST: &str = r#"
            test('checks a string mapping', () => {
                assertEqual<Record<string, string>, Expected>(true);
            });"#;

/// Build a temporary type-level declaration fixture and return its all-rules JSON report.
pub(super) fn type_level_report(helpers: &str, declarations: &str) -> serde_json::Value {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::write(
            root.join("types.test.ts"),
            format!(
                "\n            import {{ test }} from 'vitest';\n            import {{ assertEqual{helpers} }} from './helpers';\n\n            type Expected = Record<string, unknown>;\n{declarations}",
            ),
        )
        .unwrap();
    run_all_rules(root, &root.join("report"))
}
