//! Final reports retain known hook pairs without combining unrelated lifecycle owners.

#[path = "support/report.rs"]
mod report;
use report::{assert_complete, findings, report};
use serde_json::Value;

/// Count one rule after the executable population has been checked.
fn count(result: &Value, rule: &str) -> usize {
    findings(result)
        .iter()
        .filter(|finding| finding["rule"] == rule)
        .count()
}

/// Module and nested owners retain their pairs; sibling owners sharing a cell have no pair.
#[test]
fn owned_scope_controls_preserve_hook_claims() {
    let known = include_str!("../fixtures/oracle/hook-ownership/known.test.ts");
    let result = report(&[("cases.test.ts", known)], &["--vitest-major", "5"]);
    assert_complete(&result, 2);
    assert_eq!(count(&result, "redundant-hook"), 2);
    let mut lines: Vec<Vec<u64>> = findings(&result)
        .iter()
        .filter(|finding| finding["rule"] == "redundant-hook")
        .map(|finding| {
            finding["locations"]
                .as_array()
                .unwrap()
                .iter()
                .map(|location| location["line"].as_u64().unwrap())
                .collect()
        })
        .collect();
    lines.sort();
    assert_eq!(lines, [vec![4, 5], vec![9, 10]]);
    let disjoint = include_str!("../fixtures/oracle/hook-ownership/disjoint.test.ts");
    let result = report(&[("cases.test.ts", disjoint)], &["--vitest-major", "5"]);
    assert_complete(&result, 2);
    assert_eq!(count(&result, "redundant-hook"), 0);
}

/// Method spelling cannot establish a lifecycle; independent pure duplicate tests stay visible.
#[test]
fn arbitrary_callback_controls_retain_uncertainty() {
    for source in [
        include_str!("../fixtures/oracle/hook-ownership/deferred.test.ts"),
        include_str!("../fixtures/oracle/hook-ownership/eager.test.ts"),
    ] {
        let result = report(&[("cases.test.ts", source)], &["--vitest-major", "5"]);
        assert_eq!(result["testsAnalyzed"], 3);
        assert_eq!(result["unresolvedTests"], 1);
        assert_eq!(count(&result, "redundant-hook"), 0);
        assert_eq!(count(&result, "duplicate-test"), 1);
    }
}

/// An existing imported helper retains all three comparable tests and its real duplicate pair.
#[test]
fn framed_helper_retains_existing_comparison() {
    let caller = include_str!("../fixtures/oracle/hook-ownership/framed.test.ts");
    let helper = include_str!("../fixtures/oracle/hook-ownership/runner.ts");
    let result = report(
        &[("cases.test.ts", caller), ("runner.ts", helper)],
        &["--vitest-major", "5"],
    );
    assert_complete(&result, 3);
    assert_eq!(count(&result, "duplicate-test"), 1);
}
