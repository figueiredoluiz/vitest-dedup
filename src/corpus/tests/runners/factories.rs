//! Returned factory bindings, lifetime and copy-work contracts.

use super::*;

/// The exact corpus and oracle sources for erased, uninitialized and ordinary factory inputs.
fn erased_factory_inputs() -> [(&'static str, &'static str); 6] {
    [
        (
            "factory.ts",
            include_str!("../../../../fixtures/oracle/factory-erased-read/factory.ts"),
        ),
        (
            "enum.test.ts",
            include_str!("../../../../fixtures/oracle/factory-erased-read/enum.test.ts"),
        ),
        (
            "interface.test.ts",
            include_str!("../../../../fixtures/oracle/factory-erased-read/interface.test.ts"),
        ),
        (
            "type.test.ts",
            include_str!("../../../../fixtures/oracle/factory-erased-read/type.test.ts"),
        ),
        (
            "local.test.ts",
            include_str!("../../../../fixtures/oracle/factory-erased-read/local.test.ts"),
        ),
        (
            "control.test.ts",
            include_str!("../../../../fixtures/oracle/factory-erased-read/control.test.ts"),
        ),
    ]
}

/// Erased declarations cannot stand in for initialized factory parameters.
#[test]
fn returned_factory_erased_reads_stay_opaque() {
    let results = corpora(
        &erased_factory_inputs(),
        &[
            "enum.test.ts",
            "interface.test.ts",
            "type.test.ts",
            "local.test.ts",
            "control.test.ts",
        ],
    );
    assert_eq!(
        results
            .iter()
            .map(|result| result.tests.len())
            .collect::<Vec<_>>(),
        [3, 3, 3, 4, 2]
    );
    assert_all_wrappers_refused(&results[..3]);
    assert!(results[3].tests.iter().all(|case| case.exclusion.is_some()));
    for (path, result) in [
        "enum.test.ts",
        "interface.test.ts",
        "type.test.ts",
        "local.test.ts",
    ]
    .into_iter()
    .zip(&results[..4])
    {
        let outcome = owned_findings(path, result.clone());
        assert_rule_absent(outcome, Rule::DuplicateTest);
    }
    assert!(results[4].tests.iter().all(|case| case.exclusion.is_none()));
    assert_eq!(duplicate_count("control.test.ts", results[4].clone()), 1);
}

/// Copy costs refuse a repeated large modifier before preparation, retaining the small control.
#[test]
fn returned_modifier_copies_obey_the_work_bound() {
    assert_factory_copy_bound(
        include_str!("../../../../fixtures/oracle/factory-modifier-work/factory.ts"),
        include_str!("../../../../fixtures/oracle/factory-modifier-work/large.test.ts"),
        include_str!("../../../../fixtures/oracle/factory-modifier-work/control.test.ts"),
        81,
    );
}

/// Full inventories are reserved before repeated frame and normalization copies.
#[test]
fn returned_inventory_copies_obey_the_work_bound() {
    assert_factory_copy_bound(
        include_str!("../../../../fixtures/oracle/factory-inventory-work/factory.ts"),
        include_str!("../../../../fixtures/oracle/factory-inventory-work/large.test.ts"),
        include_str!("../../../../fixtures/oracle/factory-inventory-work/control.test.ts"),
        81,
    );
}

/// Parameter path storage is reserved before a large flattened selection is allocated.
#[test]
fn returned_parameter_paths_obey_copy_work_bound() {
    assert_factory_copy_bound(
        include_str!("../../../../fixtures/oracle/factory-parameter-work/factory.ts"),
        include_str!("../../../../fixtures/oracle/factory-parameter-work/large.test.ts"),
        include_str!("../../../../fixtures/oracle/factory-parameter-work/control.test.ts"),
        2,
    );
}

/// Multiple parameters consume one allowance rather than restarting copy work for each pattern.
#[test]
fn returned_parameter_paths_share_copy_work_bound() {
    assert_factory_copy_bound(
        include_str!("../../../../fixtures/oracle/factory-parameter-work/factory.ts"),
        include_str!("../../../../fixtures/oracle/factory-parameter-work/split.test.ts"),
        include_str!("../../../../fixtures/oracle/factory-parameter-work/control.test.ts"),
        2,
    );
}

/// Refuse a costly caller without losing the small caller's duplicate positive.
fn assert_factory_copy_bound(factory: &str, large: &str, control: &str, refused: usize) {
    let results = corpora(
        &[
            ("factory.ts", factory),
            ("large.test.ts", large),
            ("control.test.ts", control),
        ],
        &["large.test.ts", "control.test.ts"],
    );
    assert_eq!(results[0].tests.len(), refused);
    assert_all_wrappers_refused(&results[..1]);
    assert_eq!(results[1].tests.len(), 2);
    assert!(results[1].tests.iter().all(|case| case.exclusion.is_none()));
    let outcome = owned_findings("control.test.ts", results[1].clone());
    assert_eq!(
        outcome
            .findings
            .iter()
            .filter(|finding| finding.rule == Rule::DuplicateTest)
            .count(),
        1
    );
}

/// Suite-local captures obey invocation-time initialization while ready captures stay eligible.
#[test]
fn returned_factory_enclosing_capture_requires_initialization() {
    let late = include_str!("../../../../fixtures/oracle/factory-suite-capture/late.test.ts");
    let ready = include_str!("../../../../fixtures/oracle/factory-suite-capture/ready.test.ts");
    let results = corpora(
        &[("late.test.ts", late), ("ready.test.ts", ready)],
        &["late.test.ts", "ready.test.ts"],
    );
    assert_eq!(results[0].tests.len(), 3);
    assert_eq!(
        results[0].tests[0].exclusion,
        Some(Exclusion::RegisteredInsideFunction)
    );
    assert!(results[0].tests[1..]
        .iter()
        .all(|case| case.exclusion == Some(Exclusion::RegisteredElsewhere)));
    assert_eq!(results[1].tests.len(), 2);
    assert!(results[1].tests.iter().all(|case| case.exclusion.is_none()));
    assert_rule_absent(
        owned_outcome(vec![
            ("late.test.ts", results[0].clone()),
            ("ready.test.ts", results[1].clone()),
        ]),
        Rule::CrossFileDuplicate,
    );
}
