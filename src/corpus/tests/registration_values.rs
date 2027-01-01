//! Corpus regression controls.
use super::*;

/// The same owned default expression is accounted without dropping an independent duplicate.
#[test]
fn default_expression_keeps_owned_exclusions_and_positive_findings() {
    let files = [
        (
            "case.test.ts",
            include_str!("../../../fixtures/oracle/default-registration/case.test.ts"),
        ),
        (
            "control.test.ts",
            include_str!("../../../fixtures/oracle/default-registration/control.test.ts"),
        ),
        (
            "values.ts",
            include_str!("../../../fixtures/oracle/default-registration/values.ts"),
        ),
    ];
    assert_owned_registration_values(&files, 2);
}

/// Logical result operands use the same source in the runtime oracle and eligibility checks.
#[test]
fn logical_registration_keeps_owned_exclusions_and_positive_findings() {
    let files = [
        (
            "case.test.ts",
            include_str!("../../../fixtures/oracle/logical-registration/case.test.ts"),
        ),
        (
            "control.test.ts",
            include_str!("../../../fixtures/oracle/logical-registration/control.test.ts"),
        ),
        (
            "values.ts",
            include_str!("../../../fixtures/oracle/logical-registration/values.ts"),
        ),
    ];
    assert_owned_registration_values(&files, 10);
}

/// The oracle's callable aliases reach their invocations and leave the independent pair eligible.
#[test]
fn registration_value_aliases_keep_owned_exclusions_and_positive_findings() {
    let files = [
        (
            "case.test.ts",
            include_str!("../../../fixtures/oracle/registration-value-aliases/case.test.ts"),
        ),
        (
            "control.test.ts",
            include_str!("../../../fixtures/oracle/registration-value-aliases/control.test.ts"),
        ),
        (
            "values.ts",
            include_str!("../../../fixtures/oracle/registration-value-aliases/values.ts"),
        ),
    ];
    assert_owned_registration_values(&files, 4);
}

/// The oracle's mixed exported value is accounted while an independent duplicate pair survives.
#[test]
fn conditional_registration_keeps_owned_exclusions_and_positive_findings() {
    let files = [
        (
            "case.test.ts",
            include_str!("../../../fixtures/oracle/conditional-registration/case.test.ts"),
        ),
        (
            "control.test.ts",
            include_str!("../../../fixtures/oracle/conditional-registration/control.test.ts"),
        ),
        (
            "values.ts",
            include_str!("../../../fixtures/oracle/conditional-registration/values.ts"),
        ),
        (
            "order.test.ts",
            include_str!("../../../fixtures/oracle/conditional-registration/order.test.ts"),
        ),
    ];
    let results = runs(
        &files,
        &[
            &["case.test.ts", "control.test.ts", "order.test.ts"],
            &[
                "order.test.ts",
                "control.test.ts",
                "case.test.ts",
                "order.test.ts",
            ],
        ],
    );
    for batch in &results {
        for corpus in batch {
            assert_conditional_registration_case(corpus);
        }
    }
    let outcome = owned_outcome(vec![
        ("case.test.ts", results[0][0].clone()),
        ("control.test.ts", results[0][1].clone()),
        ("order.test.ts", results[0][2].clone()),
    ]);
    assert_eq!(outcome.findings.len(), 2, "{:?}", outcome.findings);
    assert!(outcome
        .findings
        .iter()
        .all(|finding| finding.rule == crate::model::Rule::DuplicateTest));
}

/// Escape uncertainty retains its exact placeholder while ordinary duplicate tests stay comparable.
#[test]
fn escape_roles_keep_final_exclusions_and_positive_findings() {
    for (statement, escaped) in [
        ("api;", true),
        ("api.skip;", true),
        ("typeof api;", false),
        ("const held = api;", false),
        ("export default api;", false),
    ] {
        for controls in [false, true] {
            assert_escape_role(statement, escaped, controls);
        }
    }
}

/// The same owned value-escaping helper source is run by the paired Vitest probe.
#[test]
fn owned_escape_source_keeps_both_refusal_reasons() {
    let source = include_str!("../../../fixtures/oracle/hooks-only-reach/escape-callee.test.ts")
        .replace("\r\n", "\n");
    let setup =
        include_str!("../../../fixtures/oracle/hooks-only-reach/setup.ts").replace("\r\n", "\n");
    let cases =
        include_str!("../../../fixtures/oracle/hooks-only-reach/cases.ts").replace("\r\n", "\n");
    let result = corpora(
        &[
            ("case.test.ts", &source),
            ("setup.ts", &setup),
            ("cases.ts", &cases),
        ],
        &["case.test.ts"],
    )
    .remove(0);
    assert_eq!(result.parse_errors, 0);
    assert_eq!(result.tests.len(), 2);
    assert_eq!(
        result.exclusions().get(&Exclusion::RegisteredElsewhere),
        Some(&1)
    );
    assert_eq!(
        result.exclusions().get(&Exclusion::UnprovedRunner),
        Some(&1)
    );
}

/// Owned hook-only and rewritten-binding inputs retain their distinct final eligibility.
#[test]
fn inventory_record_controls_keep_owned_binding_eligibility() {
    let closed =
        include_str!("../../../fixtures/oracle/binding-stability/annotated-binding.test.ts");
    let annotated = include_str!("../../../fixtures/oracle/binding-stability/annotated-binding.ts");
    let open = include_str!("../../../fixtures/oracle/binding-stability/reassigned-hook.test.ts");
    let reassigned = include_str!("../../../fixtures/oracle/binding-stability/reassigned-hook.ts");
    let support = include_str!("../../../fixtures/oracle/binding-stability/support.ts");
    let cases = corpora(
        &[
            ("closed.test.ts", closed),
            ("annotated-binding.ts", annotated),
            ("open.test.ts", open),
            ("reassigned-hook.ts", reassigned),
            ("support.ts", support),
        ],
        &["closed.test.ts", "open.test.ts"],
    );
    assert_eq!(cases.len(), 2);
    assert_eq!(cases[0].tests.len(), 1);
    // The open input also retains a module-load placeholder through its support import.
    assert_eq!(cases[1].tests.len(), 3);
    assert_eq!(cases[0].tests[0].title.as_deref(), Some("stays comparable"));
    assert_eq!(cases[0].tests[0].exclusion, None);
    assert_eq!(
        cases[1].exclusions().get(&Exclusion::RegisteredElsewhere),
        Some(&2)
    );
    let named: Vec<_> = cases[1]
        .tests
        .iter()
        .filter(|case| case.title.as_deref() == Some("stays comparable"))
        .collect();
    assert_eq!(named.len(), 1);
    assert_eq!(named[0].exclusion, Some(Exclusion::UnprovedRunner));
}

/// Preserve the registration exclusions and comparable controls for each file.
fn assert_conditional_registration_case(corpus: &FileCorpus) {
    assert_eq!(corpus.parse_errors, 0);
    if corpus
        .tests
        .iter()
        .any(|case| case.title.as_deref() == Some("retained left"))
    {
        assert_eq!(corpus.tests.len(), 2);
        assert!(corpus.tests.iter().all(|case| case.exclusion.is_none()));
    } else if corpus
        .tests
        .iter()
        .any(|case| case.title.as_deref() == Some("ordered left"))
    {
        assert_eq!(corpus.tests.len(), 4);
        assert_eq!(
            corpus.exclusions().get(&Exclusion::RegisteredElsewhere),
            Some(&2)
        );
        assert_eq!(
            corpus
                .tests
                .iter()
                .filter(|case| case.exclusion.is_none())
                .count(),
            2
        );
    } else {
        assert_unproved_registration_corpus(corpus, 2);
    }
}

/// Preserve each escape placeholder and the independent ordinary duplicate.
fn assert_escape_role(statement: &str, escaped: bool, controls: bool) {
    let source = format!(
        "import {{ test as api, expect }} from 'vitest';\n{statement}\n{}",
        if controls {
            "api('left', () => { expect(1).toBe(1) });\napi('right', () => { expect(1).toBe(1) });"
        } else {
            ""
        }
    );
    let result = corpora(&[("case.test.ts", &source)], &["case.test.ts"]).remove(0);
    assert_eq!(result.parse_errors, 0);
    assert_eq!(
        result.tests.len(),
        2 * usize::from(controls) + usize::from(escaped),
        "{source}: {result:?}"
    );
    let uncertain: Vec<_> = result
        .tests
        .iter()
        .filter(|test| test.exclusion == Some(Exclusion::RegisteredElsewhere))
        .collect();
    assert_eq!(uncertain.len(), usize::from(escaped), "{source}");
    if escaped {
        assert_eq!(uncertain[0].span.start, Position { line: 2, column: 1 });
        assert!(uncertain[0].title.is_none());
        assert!(!uncertain[0].trace_complete);
    }
    assert_eq!(
        result
            .tests
            .iter()
            .filter(|test| test.exclusion.is_none())
            .count(),
        2 * usize::from(controls),
        "{source}"
    );
    let outcome = owned_outcome(vec![("case.test.ts", result)]);
    assert_eq!(
        outcome
            .findings
            .iter()
            .filter(|finding| finding.rule == crate::model::Rule::DuplicateTest)
            .count(),
        usize::from(controls),
        "{source}: {:?}",
        outcome.findings
    );
}
