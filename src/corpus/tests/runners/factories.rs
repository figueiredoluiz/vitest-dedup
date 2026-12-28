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

/// Repeated factory reads share an index, with a fallback for line-dense sources.
#[test]
fn repeated_factory_reads_reuse_the_source_line_index() {
    const CALLER: &str =
        include_str!("../../../../fixtures/oracle/factory-sparse-setup/case.test.ts");
    const FACTORY: &str =
        include_str!("../../../../fixtures/oracle/factory-sparse-setup/sparse-factory.ts");
    const SUFFIX_BYTES: usize = 72 * 1024;
    let source = FACTORY
        .replace("=> test(", "=> /*😀*/ test(")
        .replace('\n', "\r\n");
    assert_eq!(source.matches("/*😀*/ test(").count(), 1);
    let prefix = source.split_once("test('case'").unwrap().0;
    let (line, column) = (
        prefix.bytes().filter(|byte| *byte == b'\n').count() + 1,
        prefix.rsplit('\n').next().unwrap().encode_utf16().count() + 1,
    );
    let read = |source: &str| {
        use crate::corpus::file_read::INDEXED_SOURCE_BYTES;

        let before = INDEXED_SOURCE_BYTES.get();
        let corpus = corpora(
            &[("case.test.ts", CALLER), ("sparse-factory.ts", source)],
            &["case.test.ts"],
        )
        .remove(0);
        assert_eq!(corpus.tests.len(), 2);
        for case in &corpus.tests {
            assert_eq!(case.exclusion, None);
            assert_eq!(case.span.start_byte as usize, prefix.len());
            assert_eq!(case.span.start.line as usize, line);
            assert_eq!(case.span.start.column as usize, column);
        }
        assert_eq!(duplicate_count("case.test.ts", corpus), 1);
        INDEXED_SOURCE_BYTES.get() - before
    };
    let baseline = read(&source);
    let padded = format!("{source}/*{}*/", "x".repeat(SUFFIX_BYTES - 4));
    let dense = format!("{source}/*{}*/", "\n".repeat(SUFFIX_BYTES - 4));
    assert_eq!(read(&padded) - baseline, SUFFIX_BYTES);
    assert_eq!(read(&dense) - baseline, 2 * SUFFIX_BYTES + source.len());
}

/// Warm invocations use each helper's own coordinates even when a second helper is interleaved.
#[test]
fn imported_factory_line_indexes_stay_with_their_sources() {
    const CALLER: &str = "import { make as left } from './left';\n\
        import { make as right } from './right';\n\
        const first = left(); first.run(); const second = right(); second.run();\n\
        const third = left(); third.run(); const fourth = right(); fourth.run();";
    const FACTORY: &str =
        include_str!("../../../../fixtures/oracle/factory-sparse-setup/sparse-factory.ts");
    let shifted = format!("\n\n{FACTORY}");
    let corpus = corpora(
        &[
            ("case.test.ts", CALLER),
            ("left.ts", FACTORY),
            ("right.ts", &shifted),
        ],
        &["case.test.ts"],
    )
    .remove(0);
    assert_eq!(corpus.tests.len(), 4);
    let first = corpus.tests[0].span;
    let second = corpus.tests[1].span;
    assert_eq!(second.start.line, first.start.line + 2);
    assert_eq!(second.start.column, first.start.column);
    assert_eq!(second.start_byte, first.start_byte + 2);
    for (case, span) in corpus.tests.iter().zip([first, second, first, second]) {
        assert_eq!(case.exclusion, None);
        assert_eq!(case.span, span);
    }
}

/// Reuse only source-local inventory and preserve output on both source-sensitive routes.
#[test]
fn imported_factory_reuses_only_source_local_inventory() {
    use crate::corpus::runners::PLANNER_INVENTORY_READS;

    const CALLER: &str =
        include_str!("../../../../fixtures/oracle/factory-sparse-setup/case.test.ts");
    const FACTORY: &str =
        include_str!("../../../../fixtures/oracle/factory-sparse-setup/sparse-factory.ts");
    for (link, expected_reads) in [
        ("", 0),
        ("import type { Marker } from './helper'\n", 4),
        ("import './helper'\n", 4),
    ] {
        let factory = format!("{link}{FACTORY}");
        let before = PLANNER_INVENTORY_READS.get();
        let corpus = corpora(
            &[
                ("case.test.ts", CALLER),
                ("sparse-factory.ts", &factory),
                (
                    "helper.ts",
                    "export type Marker = string; export const safe = true",
                ),
            ],
            &["case.test.ts"],
        )
        .remove(0);
        assert_eq!(corpus.tests.len(), 2, "{link}");
        assert!(
            corpus.tests.iter().all(|case| case.exclusion.is_none()),
            "{link}"
        );
        assert_eq!(duplicate_count("case.test.ts", corpus), 1, "{link}");
        assert_eq!(
            PLANNER_INVENTORY_READS.get() - before,
            expected_reads,
            "{link}"
        );
    }
}
