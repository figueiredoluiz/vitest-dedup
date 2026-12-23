//! Omitted table inputs cannot turn a strict read failure into a successful read.

use super::*;

/// Fields rows and positional rows retain the renderer's distinct input facts.
#[test]
fn hosted2_tagged_positional_titles() {
    for (form, source) in own_table_shapes() {
        for directive in ['i', 's', 'd', 'f', 'j', 'o'] {
            assert_own_pattern(&source, &format!("own %{directive}"), form == "array");
        }
    }
}

/// The same owned declaration in its tagged and scalar-array forms.
fn own_table_shapes() -> [(&'static str, String); 2] {
    let owned =
        include_str!("../../../fixtures/oracle/table-cutoff-registration/own-pattern.test.ts")
            .replace("\r\n", "\n");
    let needle = "describe.each`value\n${1}\n${1}`";
    assert_eq!(owned.matches(needle).count(), 1);
    assert_eq!(owned.matches("({ value })").count(), 1);
    let array = owned
        .replace(needle, "describe.each([1, 1])")
        .replace("({ value })", "value");
    [("tagged", owned), ("array", array)]
}

/// Check exact retention and limit outcomes at scarce and sufficient comparison allowances.
fn assert_own_pattern(owned: &str, pattern: &str, possible: bool) {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("own-pattern.test.ts");
    assert_eq!(owned.matches("own %O").count(), 1);
    let source = owned.replace("own %O", pattern);
    for frames in [6, 8] {
        let (corpus, _) = read_with_allowances(&path, &source, 16, frames);
        assert_record_counts(&corpus, 6, 0);
        assert_independent_names("own-pattern.test.ts", corpus.clone());
        let (engine, _) = record_table_fixture(&path, corpus.clone());
        assert_eq!(
            table_causes(&engine).hit_limits(),
            possible && frames == 6,
            "{pattern}/{frames}"
        );
        let count = owned_findings("own-pattern.test.ts", corpus)
            .findings
            .iter()
            .filter(|f| f.rule == crate::model::Rule::DuplicateEachRow)
            .count();
        assert_eq!(
            count,
            1 + usize::from(possible && frames == 8),
            "{pattern}/{frames}"
        );
    }
}

/// Unread scopes forward placeholders while later known scopes still consume work.
#[test]
fn hosted2_known_frames_after_unknown() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("unknown-middle.test.ts");
    let owned =
        include_str!("../../../fixtures/oracle/table-cutoff-registration/unknown-middle.test.ts");
    let needles = [
        "describe.each([1, 2])('outer",
        "describe.each(readRows())('middle",
        "describe.each([1, 2, 3])('deep",
    ];
    for needle in needles {
        assert_eq!(owned.matches(needle).count(), 1);
    }
    for unknown in 0..3 {
        let mut known = ["[1, 2]", "[1, 2, 3]"].into_iter();
        let mut source = owned.to_owned();
        for (i, (needle, title)) in needles
            .into_iter()
            .zip(["outer", "middle", "deep"])
            .enumerate()
        {
            let rows = if i == unknown {
                "readRows()"
            } else {
                known.next().unwrap()
            };
            source = source.replace(needle, &format!("describe.each({rows})('{title}"));
        }
        for frames in [6, 7, 64] {
            let (corpus, run) = read_with_allowances(&path, &source, 32, frames);
            assert_record_counts(
                &corpus,
                if frames == 64 { 11 } else { 6 },
                if frames == 64 { 6 } else { 1 },
            );
            assert_eq!(
                corpus
                    .tests
                    .iter()
                    .filter(|c| c.title.as_deref() == Some("retained") && c.exclusion.is_none())
                    .count(),
                3
            );
            assert_independent_names("unknown-middle.test.ts", corpus.clone());
            assert!(owned_findings("unknown-middle.test.ts", corpus.clone())
                .findings
                .iter()
                .any(|f| f.rule == crate::model::Rule::DuplicateEachRow));
            if frames < 8 {
                assert_eq!(
                    run.tables.suite_rows_used,
                    crate::corpus::table_frames::MAX_FILE_SUITE_FRAMES - frames + 6
                );
            }
            let (engine, _) = record_table_fixture(&path, corpus);
            assert_eq!(table_causes(&engine).hit_limits(), frames < 8);
        }
    }
}

/// Repeated reads constrain the same resolved parent, in either operand order.
#[test]
fn hosted2_repeated_binding_constraints() {
    assert_comparison_inputs(
        "deferred-conflict.test.ts",
        include_str!(
            "../../../fixtures/oracle/table-cutoff-registration/deferred-conflict.test.ts"
        ),
        "(1 / parent) + parent",
        &[
            ("(1 / parent) + parent", false),
            ("parent + (1 / parent)", false),
            ("(+parent) + parent", false),
            ("parent + (+parent)", false),
            ("(parent / 2) + (parent + 1)", false),
            ("'row ' + (parent / 2)", true),
            ("(parent / 2) + ' row'", true),
        ],
    );
}

/// Deferred unary minus has numeric result kinds, retaining Number division controls.
#[test]
fn hosted2_unary_result_kinds() {
    assert_comparison_inputs(
        "deferred-unary.test.ts",
        include_str!("../../../fixtures/oracle/table-cutoff-registration/deferred-unary.test.ts"),
        "(-parent) + 1",
        &[
            ("(-parent) + 1", false),
            ("1 + (-parent)", false),
            ("(-parent) + parent", false),
            ("parent + (-parent)", false),
            ("-(-parent) + 1", false),
            ("1 / -parent", true),
            ("'row ' + (-parent)", true),
        ],
    );
}

/// A table's own title uses the same independent refusal for tagged and array rows.
#[test]
fn own_patterns_do_not_reserve_comparisons() {
    for (form, owned) in own_table_shapes() {
        let field = if form == "tagged" {
            "own $value"
        } else {
            "own %i"
        };
        for (pattern, possible) in [
            ("own %O", false),
            ("own %c", false),
            ("own %%", false),
            (field, true),
            ("own", true),
        ] {
            assert_own_pattern(&owned, pattern, possible);
        }
    }
}

/// A title-independent refusal cannot consume comparison frames for any row.
#[test]
fn ancestor_patterns_do_not_reserve_comparisons() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("ancestor-pattern.test.ts");
    let owned =
        include_str!("../../../fixtures/oracle/table-cutoff-registration/ancestor-pattern.test.ts");
    for (pattern, possible) in [
        ("outer %O", false),
        ("outer %c", false),
        ("outer %%", false),
        ("outer %i", true),
        ("outer %s", true),
        ("outer", true),
    ] {
        assert_eq!(owned.matches("outer %O").count(), 1);
        let source = owned.replace("outer %O", pattern);
        for frames in [6, 24] {
            let (corpus, _) = read_with_allowances(&path, &source, 16, frames);
            assert_record_counts(&corpus, 6, 0);
            assert_independent_names("ancestor-pattern.test.ts", corpus.clone());
            let finding = owned_findings("ancestor-pattern.test.ts", corpus.clone())
                .findings
                .iter()
                .any(|f| f.rule == crate::model::Rule::DuplicateEachRow);
            assert_eq!(finding, possible && frames == 24, "{pattern}/{frames}");
            let (engine, _) = record_table_fixture(&path, corpus);
            assert_eq!(
                table_causes(&engine).hit_limits(),
                possible && frames == 6,
                "{pattern}/{frames}"
            );
        }
    }
}

/// An unread deeper table does not discard a prefix already known to exceed the allowance.
#[test]
fn unknown_prefix_keeps_later_frames() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("unknown-prefix.test.ts");
    let source =
        include_str!("../../../fixtures/oracle/table-cutoff-registration/unknown-prefix.test.ts");
    for frames in [3, 4, 7] {
        let (corpus, _) = read_with_allowances(&path, source, 32, frames);
        assert_record_counts(&corpus, 5, 1);
        assert_eq!(
            corpus
                .tests
                .iter()
                .filter(|c| c.title.as_deref() == Some("retained") && c.exclusion.is_none())
                .count(),
            2,
            "{frames}"
        );
        assert_independent_names("unknown-prefix.test.ts", corpus.clone());
        let (engine, _) = record_table_fixture(&path, corpus);
        assert!(table_causes(&engine).hit_limits());
    }
    let (corpus, _) = read_with_allowances(&path, source, 32, 64);
    assert_record_counts(&corpus, 10, 6);
    assert_independent_names("unknown-prefix.test.ts", corpus.clone());
    assert!(owned_findings("unknown-prefix.test.ts", corpus.clone())
        .findings
        .iter()
        .any(|f| f.rule == crate::model::Rule::DuplicateEachRow));
    let (engine, _) = record_table_fixture(&path, corpus);
    assert!(!table_causes(&engine).hit_limits());
}

/// An ordinary suite's percent spelling is literal and must not use table rendering refusals.
#[test]
fn ordinary_suite_patterns_preserve_comparisons() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("ordinary-prefix.test.ts");
    let owned =
        include_str!("../../../fixtures/oracle/table-cutoff-registration/ancestor-pattern.test.ts");
    let needle = "describe.each([1, 2])('outer %O', parent => {";
    assert_eq!(owned.matches(needle).count(), 1);
    assert_eq!(owned.matches("expect(parent).toBe(parent)").count(), 1);
    let source = owned
        .replace(needle, "describe('outer %O', () => {")
        .replace("expect(parent).toBe(parent)", "expect(1).toBe(1)");
    let (corpus, _) = read_with_allowances(&path, &source, 16, 4);
    assert_record_counts(&corpus, 4, 0);
    assert_independent_names("ordinary-prefix.test.ts", corpus.clone());
    assert!(owned_findings("ordinary-prefix.test.ts", corpus.clone())
        .findings
        .iter()
        .any(|f| f.rule == crate::model::Rule::DuplicateEachRow));
    let (engine, _) = record_table_fixture(&path, corpus);
    assert!(!table_causes(&engine).hit_limits());
}

/// Capped tagged bindings agree with concrete binding about inherited and own header keys.
#[test]
fn tagged_headers_preserve_only_proved_weights() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("tagged-inherited.test.ts");
    let owned =
        include_str!("../../../fixtures/oracle/table-cutoff-registration/tagged-inherited.test.ts");
    for needle in ["hasOwnProperty", "each`value", "row $value"] {
        assert_eq!(owned.matches(needle).count(), 1);
    }
    for key in [
        "hasOwnProperty",
        "isPrototypeOf",
        "propertyIsEnumerable",
        "toLocaleString",
        "__defineGetter__",
        "__lookupSetter__",
    ] {
        for own in [false, true] {
            let source = owned.replace("hasOwnProperty", key);
            let source = if own {
                source
                    .replace("each`value", &format!("each`{key}"))
                    .replace("row $value", &format!("row ${key}"))
            } else {
                source
            };
            for cases in [0, 3] {
                let (corpus, _) = read_with_allowances(&path, &source, cases, 16);
                assert_record_counts(
                    &corpus,
                    if cases == 0 { 3 } else { 5 },
                    if cases == 0 {
                        1
                    } else if own {
                        0
                    } else {
                        3
                    },
                );
                assert_independent_names("tagged-inherited.test.ts", corpus.clone());
                let (engine, _) = record_table_fixture(&path, corpus);
                assert_eq!(
                    engine.eligible,
                    if own || cases > 0 { 5 } else { 3 },
                    "{key}/{own}/{cases}"
                );
                assert_eq!(table_causes(&engine).hit_limits(), cases == 0);
            }
        }
    }
}

/// Deferred result kinds preserve every concrete refusal and retain numeric positive controls.
#[test]
fn deferred_kinds_do_not_reserve_impossible_comparisons() {
    assert_comparison_inputs(
        "deferred-kind.test.ts",
        include_str!("../../../fixtures/oracle/table-cutoff-registration/deferred-kind.test.ts"),
        "1 / ('prefix' + parent)",
        &[
            ("1 / ('prefix' + parent)", false),
            ("('prefix' + parent) / 1", false),
            ("1 / (void parent)", false),
            ("(void parent) / 1", false),
            ("(parent / 2) + 1", false),
            ("1 + (parent / 2)", false),
            ("'row ' + (parent / 2)", true),
            ("1 / parent", true),
            ("parent / 2", true),
        ],
    );
}

/// Parent-dependent callee admission is unchanged and precedes the comparison lookahead.
#[test]
fn parent_bound_rows_preserve_existing_prefix_admission() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("parent-bound.test.ts");
    let owned = include_str!(
        "../../../fixtures/oracle/table-cutoff-registration/binary-input-comparison.test.ts"
    );
    assert_eq!(owned.matches("parent + (100 * 2)").count(), 1);
    assert_eq!(owned.matches("describe.each([1, 1])").count(), 1);
    for dependent in [false, true] {
        let source = owned.replace("parent + (100 * 2)", "1");
        let source = if dependent {
            source.replace("describe.each([1, 1])", "describe.each([parent, parent])")
        } else {
            source
        };
        crate::testing::project(&source, &[], false, |_, parsed, found, _| {
            let site = found
                .sites
                .iter()
                .find(|site| site.title.as_deref() == Some("inner %i"))
                .unwrap();
            assert_eq!(
                crate::normal::row_identity::suite_prefix_known(parsed, site.node, site.provenance),
                !dependent
            );
        });
        let (corpus, run) = read_with_allowances(&path, &source, 16, 64);
        assert_record_counts(&corpus, 6, 0);
        assert_independent_names("parent-bound.test.ts", corpus.clone());
        assert_eq!(
            run.tables.comparison_preflights,
            if dependent { 1 } else { 2 }
        );
        assert_eq!(
            owned_findings("parent-bound.test.ts", corpus.clone())
                .findings
                .iter()
                .any(|f| f.rule == crate::model::Rule::DuplicateEachRow),
            !dependent
        );
        let (engine, _) = record_table_fixture(&path, corpus);
        assert!(!table_causes(&engine).hit_limits());
    }
}

/// Ordinary collection needs no omitted-population reachability scan, even at zero allowance.
#[test]
fn ordinary_collection_skips_cutoff_reachability() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("ordinary-collection.test.ts");
    let owned = include_str!(
        "../../../fixtures/oracle/table-cutoff-registration/ordinary-collection.test.ts"
    );
    for size in [1, 64, 128] {
        let array = format!(
            "[{}]",
            (0..size)
                .map(|n| n.to_string())
                .collect::<Vec<_>>()
                .join(",")
        );
        let source = owned.replace("[0]", &array);
        for cases in [0, crate::corpus::MAX_TABLE_CASES_PER_FILE] {
            crate::normal::JUMP_SCANS.with(|count| count.set(0));
            let (corpus, _) = read_with_allowances(&path, &source, cases, 16);
            assert_record_counts(&corpus, 3, 0);
            assert_independent_names("ordinary-collection.test.ts", corpus.clone());
            let (engine, _) = record_table_fixture(&path, corpus);
            assert_eq!(engine.eligible, 3);
            assert!(!table_causes(&engine).any());
            assert_eq!(
                crate::normal::JUMP_SCANS.with(|count| count.get()),
                0,
                "{size}/{cases}"
            );
        }
    }
}

/// Read an owned source with explicit remaining case and frame allowances.
fn read_with_allowances(
    path: &Path,
    source: &str,
    cases: usize,
    frames: usize,
) -> (FileCorpus, Run) {
    fs::write(path, source).unwrap();
    let mut run = Run::default();
    run.tables.cases_used = crate::corpus::MAX_TABLE_CASES_PER_FILE - cases;
    run.tables.suite_rows_used = crate::corpus::table_frames::MAX_FILE_SUITE_FRAMES - frames;
    let corpus = read_table_fixture(path, source, &mut run);
    (corpus, run)
}

/// Count extracted records and refusals before checking retained findings or gate weights.
fn assert_record_counts(corpus: &FileCorpus, records: usize, refused: usize) {
    assert_eq!(corpus.tests.len(), records);
    assert_eq!(
        corpus
            .tests
            .iter()
            .filter(|case| case.exclusion.is_some())
            .count(),
        refused
    );
}

/// Body-only exclusions retain the registration weight already established by input facts.
#[test]
fn body_excluded_cutoffs_preserve_proved_weight() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("body-weight.test.ts");
    let source =
        include_str!("../../../fixtures/oracle/table-cutoff-registration/body-weight.test.ts");
    let (corpus, _) = read_with_allowances(&path, source, 0, 16);
    assert_record_counts(&corpus, 4, 1);
    let reader = corpus
        .tests
        .iter()
        .find(|case| case.title.as_deref() == Some("reader %i"))
        .unwrap();
    assert_eq!(reader.exclusion, Some(Exclusion::OrderDependentState));
    assert_eq!(reader.table_instances, Some(3));
    assert_independent_names("body-weight.test.ts", corpus.clone());
    let (engine, _) = record_table_fixture(&path, corpus);
    assert_eq!(engine.eligible, 6);
    assert!(table_causes(&engine).failed_reads() && table_causes(&engine).hit_limits());
}

/// Unknown preceding execution prevents a table count from claiming successful registration.
#[test]
fn skipped_rows_require_preceding_completion() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("preceding-statement.test.ts");
    let source = include_str!(
        "../../../fixtures/oracle/table-cutoff-registration/preceding-statement.test.ts"
    );
    for prefix in [
        "JSON.parse(row)",
        "JSON.parse('1')",
        "const local = [1, 2]",
        "0;",
    ] {
        let source = source.replace("JSON.parse(row)", prefix);
        let (corpus, _) = read_with_allowances(&path, &source, 0, 16);
        assert_record_counts(&corpus, 3, 1);
        assert_independent_names("preceding-statement.test.ts", corpus.clone());
        let (engine, _) = record_table_fixture(&path, corpus);
        assert_eq!(
            engine.eligible,
            if prefix.starts_with("JSON") { 3 } else { 8 },
            "{prefix}"
        );
        assert!(table_causes(&engine).failed_reads() && table_causes(&engine).hit_limits());
    }
}

/// Check each input's extraction, comparison and limit outcome with scarce and ample work.
fn assert_comparison_inputs(file: &str, source: &str, needle: &str, inputs: &[(&str, bool)]) {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join(file);
    assert!(source.contains(needle));
    for &(input, potential) in inputs {
        for frames in [6, 24] {
            let source = source.replace(needle, input);
            let (corpus, _) = read_with_allowances(&path, &source, 16, frames);
            assert_record_counts(&corpus, 6, 0);
            assert_independent_names(file, corpus.clone());
            let finding = owned_findings(file, corpus.clone())
                .findings
                .iter()
                .any(|finding| finding.rule == crate::model::Rule::DuplicateEachRow);
            assert_eq!(
                finding,
                potential && frames == 24,
                "{input}, frames={frames}"
            );
            let (engine, _) = record_table_fixture(&path, corpus);
            assert_eq!(
                table_causes(&engine).hit_limits(),
                potential && frames == 6,
                "{input}, frames={frames}"
            );
        }
    }
}

/// A binding-independent input refusal is unchanged by supplied parent values.
#[test]
fn static_input_comparisons_do_not_report_limits() {
    assert_comparison_inputs(
        "static-input-comparison.test.ts",
        include_str!(
            "../../../fixtures/oracle/table-cutoff-registration/static-input-comparison.test.ts"
        ),
        "100 * 2",
        &[("100 * 2", false), ("100 / 2", true), ("parent", true)],
    );
}

/// Header entry cannot prove completion of the rest of its containing statement.
#[test]
fn header_registration_requires_statement_continuation() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("header-continuation.test.ts");
    let owned = include_str!(
        "../../../fixtures/oracle/table-cutoff-registration/header-continuation.test.ts"
    );
    assert_unweighted_cutoff(&path, owned, 0, 16);
}

/// A consumed jump does not prove that execution reaches that jump or the next iteration.
#[test]
fn nested_jump_keeps_ordinary_population_uncertain() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("nested-jump-completion.test.ts");
    let source = include_str!(
        "../../../fixtures/oracle/table-cutoff-registration/nested-jump-completion.test.ts"
    );
    let (corpus, _) = read_with_allowances(&path, source, 16, 16);
    assert_record_counts(&corpus, 3, 1);
    assert_independent_names("nested-jump-completion.test.ts", corpus.clone());
    let (engine, _) = record_table_fixture(&path, corpus);
    assert_eq!(engine.eligible, 3);
}

/// The scalar reader refuses unsupported unary operations before discovering row dependencies.
#[test]
fn unsupported_unary_inputs_do_not_reserve_comparisons() {
    assert_comparison_inputs(
        "static-input-comparison.test.ts",
        include_str!(
            "../../../fixtures/oracle/table-cutoff-registration/static-input-comparison.test.ts"
        ),
        "100 * 2",
        &[
            ("-(~parent)", false),
            ("!parent", false),
            ("typeof parent", false),
            ("-parent", true),
            ("+parent", true),
            ("void parent", true),
        ],
    );
}

/// Both required binary operands participate in the existing scalar refusal proof.
#[test]
fn unsupported_binary_inputs_do_not_reserve_comparisons() {
    assert_comparison_inputs(
        "binary-input-comparison.test.ts",
        include_str!(
            "../../../fixtures/oracle/table-cutoff-registration/binary-input-comparison.test.ts"
        ),
        "parent + (100 * 2)",
        &[
            ("parent + (100 * 2)", false),
            ("(100 * 2) + parent", false),
            ("parent / (100 * 2)", false),
            ("parent / 'text'", false),
            ("'text' / parent", false),
            ("parent / 2", true),
            ("1 / parent", true),
            ("'child' + parent", true),
        ],
    );
}

/// Missing parent data cannot hide an independent member-read refusal.
#[test]
fn unsupported_member_inputs_do_not_reserve_comparisons() {
    let owned = include_str!(
        "../../../fixtures/oracle/table-cutoff-registration/member-input-comparison.test.ts"
    );
    for (declaration, input, potential) in [
        ("let timeouts = [100, 200]", "timeouts[parent]", false),
        ("const timeouts = [100, 200]", "timeouts[parent]", false),
        ("const timeouts = [100, 200]", "parent[parent]", false),
        ("const timeouts = [100, 200]", "timeouts[0] / parent", true),
    ] {
        let source = owned.replace("let timeouts = [100, 200]", declaration);
        assert_comparison_inputs(
            "member-input-comparison.test.ts",
            &source,
            "timeouts[parent]",
            &[(input, potential)],
        );
    }
    for (value, input, potential) in [
        (
            "{ first: parent, second: 100 * 2 }",
            "timeouts.first",
            false,
        ),
        ("{ first: parent, second: 100 / 2 }", "timeouts.first", true),
        ("{ first: parent }", "timeouts.absent", false),
        ("[parent, 100 * 2]", "timeouts[0]", false),
        ("[parent, 100 / 2]", "timeouts[0]", true),
        ("[parent, , 100]", "timeouts[0]", false),
    ] {
        let source = owned.replace("let timeouts = [100, 200]\n", "").replace(
            "parent => {",
            &format!("parent => {{ const timeouts = {value};"),
        );
        assert_comparison_inputs(
            "member-input-comparison.test.ts",
            &source,
            "timeouts[parent]",
            &[(input, potential)],
        );
    }
}

/// Fewer than two rows admitted by the shared proof cannot create a comparison cutoff.
#[test]
fn refused_row_identities_do_not_report_comparison_limits() {
    let root = tempfile::tempdir().unwrap();
    let file = "one-comparable-row.test.ts";
    let path = root.path().join(file);
    let owned = include_str!(
        "../../../fixtures/oracle/table-cutoff-registration/one-comparable-row.test.ts"
    );
    for (rows, count, potential, matches, probed) in [
        ("[null, null]", 2, false, false, 2),
        ("[null, 1]", 2, false, false, 2),
        ("[1, null]", 2, false, false, 2),
        ("[null, null, 1]", 3, false, false, 3),
        ("[1, null, null]", 3, false, false, 3),
        ("[1, 1]", 2, true, true, 2),
        ("[1, 2]", 2, true, false, 2),
        ("[1, null, 1]", 3, true, true, 3),
        ("[1, 1, null]", 3, true, true, 2),
    ] {
        for tight in [true, false] {
            let frames = if tight { count + 1 } else { count * 2 + 4 };
            let source = owned.replace("[null, 1]", rows);
            let (corpus, run) = read_with_allowances(&path, &source, 16, frames);
            assert_record_counts(&corpus, count + 2, 0);
            assert_eq!(run.tables.comparison_rows_probed, probed);
            if !potential {
                assert_eq!(run.tables.comparison_rows_materialized, 0);
            }
            assert_independent_names(file, corpus.clone());
            let finding = owned_findings(file, corpus.clone())
                .findings
                .iter()
                .any(|f| f.rule == crate::model::Rule::DuplicateEachRow);
            assert_eq!(finding, matches && !tight, "{rows}/{frames}");
            let (engine, _) = record_table_fixture(&path, corpus);
            assert_eq!(
                table_causes(&engine).hit_limits(),
                potential && tight,
                "{rows}/{frames}"
            );
        }
    }
    for budget in [0, 511] {
        let source = owned.replace("[null, 1]", "[1, null]");
        fs::write(&path, &source).unwrap();
        let mut run = Run::default();
        run.tables.suite_rows_used = crate::corpus::table_frames::MAX_FILE_SUITE_FRAMES - 3;
        run.tables.operand_work_left = budget;
        let corpus = read_table_fixture(&path, &source, &mut run);
        assert_record_counts(&corpus, 4, 0);
        assert_eq!(run.tables.comparison_rows_probed, usize::from(budget > 0));
        let (engine, _) = record_table_fixture(&path, corpus);
        assert!(table_causes(&engine).hit_limits());
    }
}

/// A comparison's own callback parameter is absent from every planned parent frame.
#[test]
fn own_row_inputs_do_not_reserve_parent_comparisons() {
    assert_comparison_inputs(
        "own-input-comparison.test.ts",
        include_str!(
            "../../../fixtures/oracle/table-cutoff-registration/own-input-comparison.test.ts"
        ),
        "timeout: value",
        &[("timeout: value", false), ("timeout: parent", true)],
    );
}

/// Empty or already excluded children require no suite closure traversal.
#[test]
fn refused_children_skip_comparison_preflight() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("empty-comparison.test.ts");
    let owned = include_str!(
        "../../../fixtures/oracle/table-cutoff-registration/own-input-comparison.test.ts"
    );
    for empty in [false, true] {
        let source = if empty {
            owned.replace(
                "test('child', { timeout: value }, () => expect(parent).toBe(parent))",
                "",
            )
        } else {
            owned.to_owned()
        };
        let (corpus, run) = read_with_allowances(&path, &source, 0, 24);
        assert_record_counts(
            &corpus,
            if empty { 2 } else { 3 },
            if empty { 0 } else { 1 },
        );
        assert_eq!(run.tables.comparison_preflights, 0);
        assert_independent_names("empty-comparison.test.ts", corpus);
    }
}

/// Every repeated body's suffix must complete before its full multiplier is established.
#[test]
fn skipped_rows_require_iteration_continuation() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("iteration-suffix.test.ts");
    let source =
        include_str!("../../../fixtures/oracle/table-cutoff-registration/iteration-suffix.test.ts");
    let callbacks = ["forEach", "map"].map(|method| {
        source
            .replace(
                "for (const item of ['1', '2']) {",
                &format!("['1', '2'].{method}(item => {{"),
            )
            .replace("\n}\ntest('independent'", "\n})\ntest('independent'")
    });
    let suite = source
        .replace("{ expect, test }", "{ describe, expect, test }")
        .replace(
            "for (const item of ['1', '2']) {",
            "describe.each(['1', '2'])('parent %s', item => {",
        )
        .replace("\n}\ntest('independent'", "\n})\ntest('independent'");
    for source in [
        source.to_owned(),
        source.replace(
            "for (const item of ['1', '2']) {",
            "for (let item = 0; item < 2; item++) {",
        ),
        callbacks[0].clone(),
        callbacks[1].clone(),
        suite,
        source
            .replace("  test.each", "  { test.each")
            .replace("\n  JSON.parse", "\n  }\n  JSON.parse"),
    ] {
        for suffix in [
            "JSON.parse(item)",
            "0;",
            "const local = [1, 2]",
            "for (const local of [1]) { break }",
        ] {
            let source = source.replace("JSON.parse(item)", suffix);
            let (corpus, _) = read_with_allowances(&path, &source, 0, 16);
            assert_record_counts(&corpus, 3, 1);
            assert_independent_names("iteration-suffix.test.ts", corpus.clone());
            let (engine, _) = record_table_fixture(&path, corpus);
            assert_eq!(
                engine.eligible,
                if suffix.starts_with("JSON") || suffix.starts_with("for (") {
                    3
                } else {
                    8
                },
                "{source}"
            );
            assert!(table_causes(&engine).failed_reads() && table_causes(&engine).hit_limits());
        }
    }
}

/// An absent ancestor title pattern cannot become renderable by supplying row values.
#[test]
fn unknown_prefix_titles_do_not_report_comparison_limits() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("prefix-title-comparison.test.ts");
    let source = include_str!(
        "../../../fixtures/oracle/table-cutoff-registration/prefix-title-comparison.test.ts"
    );
    for tabled in [false, true] {
        let source = if tabled {
            source.to_owned()
        } else {
            source
                .replace("describe.each([1, 2])", "describe")
                .replace("parent => {", "() => {")
                .replace("expect(parent).toBe(parent)", "expect(1).toBe(1)")
        };
        for (title, known) in [
            ("String('outer')", false),
            ("'outer'", true),
            ("('outer' as string)", true),
        ] {
            let scarce = if tabled { 6 } else { 2 };
            for frames in [scarce, 24] {
                let source = source.replace("String('outer')", title);
                let (corpus, _) = read_with_allowances(&path, &source, 16, frames);
                assert_record_counts(&corpus, if tabled { 6 } else { 4 }, 0);
                assert_independent_names("prefix-title-comparison.test.ts", corpus.clone());
                let row_finding = owned_findings("prefix-title-comparison.test.ts", corpus.clone())
                    .findings
                    .iter()
                    .any(|finding| finding.rule == crate::model::Rule::DuplicateEachRow);
                assert_eq!(row_finding, known && frames == 24, "{title}, {frames}");
                let (engine, _) = record_table_fixture(&path, corpus);
                assert_eq!(
                    table_causes(&engine).hit_limits(),
                    known && frames == scarce,
                    "{title}, {frames}"
                );
            }
        }
    }
}

/// Structurally ineligible suite comparisons cannot consume frames or report a cutoff.
#[test]
fn concise_suite_comparisons_do_not_report_limits() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("concise-comparison.test.ts");
    let source = include_str!(
        "../../../fixtures/oracle/table-cutoff-registration/concise-comparison.test.ts"
    );
    let (imports, registrations) = source.split_once("describe.each").unwrap();
    let (suites, controls) = registrations.split_once("test('independent'").unwrap();
    for (source, frames) in [
        (source.to_owned(), 6),
        (
            format!(
                "{imports}describe.each([1])('wrapper %i', () => {{ describe.each{suites} }})\ntest('independent'{controls}"
            ),
            7,
        ),
    ] {
        let (corpus, _) = read_with_allowances(&path, &source, 16, frames);
        assert_record_counts(&corpus, 6, 0);
        assert_independent_names("concise-comparison.test.ts", corpus.clone());
        let (engine, _) = record_table_fixture(&path, corpus);
        assert!(!table_causes(&engine).any());
    }
}

/// A refused complete child plan leaves both case and frame capacity for later declarations.
#[test]
fn partial_child_plans_preserve_later_frames() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("partial-child.test.ts");
    let source =
        include_str!("../../../fixtures/oracle/table-cutoff-registration/partial-child.test.ts");
    for cases in [2, 3, 5] {
        let (corpus, run) = read_with_allowances(&path, source, cases, 3);
        assert_record_counts(&corpus, 4, 1);
        assert_eq!(
            run.tables.suite_rows_used,
            crate::corpus::table_frames::MAX_FILE_SUITE_FRAMES - 2
        );
        assert!(corpus
            .tests
            .iter()
            .any(|case| case.title.as_deref() == Some("retained") && case.exclusion.is_none()));
        assert_independent_names("partial-child.test.ts", corpus.clone());
        let (engine, _) = record_table_fixture(&path, corpus);
        assert_eq!(engine.eligible, 9);
        assert!(table_causes(&engine).hit_limits());
    }
}

/// Comparison rows and their parents must fit together before either spends the allowance.
#[test]
fn comparison_plans_reserve_rows_before_frames() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("comparison-reservation.test.ts");
    let source = include_str!(
        "../../../fixtures/oracle/table-cutoff-registration/comparison-reservation.test.ts"
    );
    let (corpus, run) = read_with_allowances(&path, source, 16, 12);
    assert_record_counts(&corpus, 10, 0);
    assert_eq!(run.tables.comparison_rows_materialized, 2);
    assert_independent_names("comparison-reservation.test.ts", corpus.clone());
    assert!(
        owned_findings("comparison-reservation.test.ts", corpus.clone())
            .findings
            .iter()
            .any(|finding| finding.rule == crate::model::Rule::DuplicateEachRow)
    );
    let (engine, _) = record_table_fixture(&path, corpus);
    assert!(table_causes(&engine).hit_limits());
}

/// Refused callback forms keep one marker while supported tagged bindings keep their rows.
#[test]
fn unsupported_tagged_cutoffs_keep_one_placeholder() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("tagged-weight.test.ts");
    let source =
        include_str!("../../../fixtures/oracle/table-cutoff-registration/tagged-weight.test.ts");
    let first = source.find("test.each").unwrap();
    let second = first + source[first + 1..].find("test.each").unwrap() + 1;
    let controls = source.find("test('independent'").unwrap();
    let supported_first = format!(
        "{}{}{}{}",
        &source[..first],
        &source[second..controls],
        &source[first..second],
        &source[controls..]
    );
    for (source, eligible) in [(source, 4), (supported_first.as_str(), 6)] {
        let (corpus, _) = read_with_allowances(&path, source, 0, 16);
        assert_record_counts(&corpus, 4, 2);
        assert_independent_names("tagged-weight.test.ts", corpus.clone());
        let (engine, _) = record_table_fixture(&path, corpus);
        assert_eq!(engine.eligible, eligible);
        assert!(table_causes(&engine).failed_reads() && table_causes(&engine).hit_limits());
    }
}

/// Unsupported tagged callback inputs cannot retain weights through body-only exits.
#[test]
fn capped_tagged_callbacks_validate_before_body_exclusions() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("tagged-empty-callback.test.ts");
    let owned = include_str!(
        "../../../fixtures/oracle/table-cutoff-registration/tagged-empty-callback.test.ts"
    );
    for (callback, supported) in [
        ("row => BODY", false),
        ("(row = {}) => BODY", false),
        ("(...rows) => BODY", false),
        ("function(row) BODY", false),
        ("({ value }) => BODY", true),
        ("() => BODY", true),
    ] {
        for empty in [true, false] {
            let callback =
                callback.replace("BODY", if empty { "{}" } else { "{ expect(1).toBe(1) }" });
            let source = owned.replace("row => {}", &callback);
            for cases in [0, 3] {
                let (corpus, _) = read_with_allowances(&path, &source, cases, 16);
                let capped = cases == 0;
                assert_record_counts(
                    &corpus,
                    if capped { 3 } else { 5 },
                    if capped {
                        1
                    } else if empty || !supported {
                        3
                    } else {
                        0
                    },
                );
                assert_independent_names("tagged-empty-callback.test.ts", corpus.clone());
                let (engine, _) = record_table_fixture(&path, corpus);
                assert_eq!(
                    engine.eligible,
                    if capped && !supported { 3 } else { 5 },
                    "{callback}/{cases}"
                );
                assert_eq!(table_causes(&engine).hit_limits(), capped);
            }
        }
    }
}

/// Structural input refusals precede frames without rejecting parent-dependent values.
#[test]
fn sparse_suite_comparisons_do_not_report_limits() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("sparse-comparison.test.ts");
    let source = include_str!(
        "../../../fixtures/oracle/table-cutoff-registration/sparse-comparison.test.ts"
    );
    for (rows, title, refused) in [
        ("[1, , 1]", "'child'", 0),
        ("[1, 1]", "'child'", 0),
        ("[1, 1]", "'child' + parent", 4),
    ] {
        for frames in [6, 24] {
            let source = source.replace("[1, , 1]", rows).replace("'child'", title);
            let (corpus, _) = read_with_allowances(&path, &source, 16, frames);
            assert_record_counts(&corpus, 6, refused);
            assert_independent_names("sparse-comparison.test.ts", corpus.clone());
            let row_finding = owned_findings("sparse-comparison.test.ts", corpus.clone())
                .findings
                .iter()
                .any(|finding| finding.rule == crate::model::Rule::DuplicateEachRow);
            assert_eq!(
                row_finding,
                refused == 0 && rows != "[1, , 1]" && frames == 24,
                "rows={rows}, title={title}, frames={frames}"
            );
            let (engine, _) = record_table_fixture(&path, corpus);
            assert_eq!(
                table_causes(&engine).hit_limits(),
                refused == 0 && rows != "[1, , 1]" && frames == 6,
                "rows={rows}, title={title}, frames={frames}"
            );
        }
    }
}

/// Wide data weights are shared; missing module syntax still preserves one marker.
#[test]
fn large_table_weights_keep_bounded_data_fallback() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("large-table.test.ts");
    let source = include_str!(
        "../../../fixtures/oracle/table-cutoff-registration/transparent-callee.test.ts"
    );
    for count in [255, 256, 512, 4096] {
        let rows = vec!["1"; count].join(",");
        let source = source.replace("[1, 2]", &format!("[{rows}]"));
        let (corpus, run) = read_with_allowances(&path, &source, 0, 16);
        assert_record_counts(&corpus, 3, 1);
        assert_independent_names("large-table.test.ts", corpus.clone());
        let (engine, _) = record_table_fixture(&path, corpus);
        assert_eq!(engine.eligible, if count < 4096 { count + 2 } else { 3 });
        assert!(run.tables.operand_work_left > 0);
        assert!(table_causes(&engine).failed_reads() && table_causes(&engine).hit_limits());
    }
}

/// Root cutoff markers reuse module contexts rather than normalizing unrelated scopes.
#[test]
fn root_cutoffs_do_not_normalize_suite_contexts() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("context-cutoffs.test.ts");
    let source =
        include_str!("../../../fixtures/oracle/table-cutoff-registration/context-cutoffs.test.ts");
    for (source, cases, records, refused) in [
        (source.to_owned(), 0, 5, 2),
        (
            include_str!(
                "../../../fixtures/oracle/table-cutoff-registration/frame-context-cutoffs.test.ts"
            )
            .to_owned(),
            crate::corpus::MAX_TABLE_CASES_PER_FILE,
            7,
            1,
        ),
    ] {
        let (corpus, run) = read_with_allowances(&path, &source, cases, 0);
        assert_record_counts(&corpus, records, refused);
        assert_eq!(run.tables.frame_contexts_normalized, 0);
        assert_independent_names("context-cutoffs.test.ts", corpus);
    }
}

/// Completion of computed registration inputs cannot be inferred from table lengths.
#[test]
fn capped_populations_require_completed_operands() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("operands.test.ts");
    let source =
        include_str!("../../../fixtures/oracle/table-cutoff-registration/operands.test.ts");
    for (cases, frames) in [(0, 0), (0, 16), (16, 0)] {
        assert_unweighted_cutoff(&path, source, cases, frames);
    }
}

/// Source form cannot turn an unproved operand into a known skipped population.
#[test]
fn cutoff_operand_forms_share_completion_facts() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("operands.test.ts");
    let owned = include_str!("../../../fixtures/oracle/table-cutoff-registration/operands.test.ts");
    for binding in ["label", "renamed"] {
        for (declaration, value, proved) in [
            (
                format!("const {binding} = 'row';"),
                binding.to_owned(),
                true,
            ),
            (
                format!("export const {binding} = 'row';"),
                binding.to_owned(),
                true,
            ),
            (format!("let {binding} = 'row';"), binding.to_owned(), false),
            (
                format!("declare const {binding}: string;"),
                binding.to_owned(),
                false,
            ),
            (String::new(), "('row' as string)".to_owned(), true),
            (String::new(), "makeTitle(row)".to_owned(), false),
            (String::new(), "`${row}`".to_owned(), false),
            (
                String::new(),
                "({toString(){return 'row'}})".to_owned(),
                false,
            ),
            (String::new(), "'row', {timeout: 10}".to_owned(), false),
        ] {
            let source = format!(
                "{declaration}\n{}",
                owned.replace("makeTitle(row), value =>", &format!("{value}, value =>"))
            );
            for frames in [0, 16] {
                let (corpus, _) = read_with_allowances(&path, &source, 0, frames);
                assert_record_counts(&corpus, 3, 1);
                assert_independent_names("operands.test.ts", corpus.clone());
                let (engine, _) = record_table_fixture(&path, corpus);
                assert_eq!(engine.eligible, if proved { 6 } else { 3 }, "{source}");
                assert!(table_causes(&engine).failed_reads() && table_causes(&engine).hit_limits());
            }
        }
    }
}

/// Enclosing operands and table cells require their own completion and coercion facts.
#[test]
fn cutoff_inputs_include_ancestors_and_table_cells() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("operands.test.ts");
    let owned = include_str!("../../../fixtures/oracle/table-cutoff-registration/operands.test.ts")
        .replace("makeTitle(row), value =>", "'row', value =>");
    for source in [
        owned.replace("'suite %i'", "makeTitle(0)"),
        owned.replace("'suite %i', row =>", "'suite %i', {timeout: 10}, row =>"),
        owned.replace(
            "test.each([1, 2])",
            "test.each([makeTitle(1), makeTitle(2)])",
        ),
        owned.replace("test.each([1, 2])", "test.each([{toString(){throw 1}}, 2])"),
    ] {
        assert_unweighted_cutoff(&path, &source, 0, 0);
    }
    for budget in [0, 1, 2, 256] {
        fs::write(&path, &owned).unwrap();
        let mut run = Run::default();
        run.tables.cases_used = crate::corpus::MAX_TABLE_CASES_PER_FILE;
        run.tables.operand_work_left = budget;
        let corpus = read_table_fixture(&path, &owned, &mut run);
        assert_record_counts(&corpus, 3, 1);
        assert_independent_names("operands.test.ts", corpus.clone());
        let (engine, _) = record_table_fixture(&path, corpus);
        assert_eq!(engine.eligible, 3);
        assert_eq!(run.tables.operand_work_left, 0);
    }
}

/// A discarded plain child must leave the frames needed for earlier row comparisons.
#[test]
fn exhausted_cases_preserve_completed_suite_comparisons() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("frame-cutoffs.test.ts");
    let source =
        include_str!("../../../fixtures/oracle/table-cutoff-registration/frame-cutoffs.test.ts");
    let (corpus, run) = read_with_allowances(&path, source, 2, 4);
    assert_record_counts(&corpus, 5, 1);
    assert_eq!(run.tables.comparison_rows_materialized, 2);
    assert_independent_names("frame-cutoffs.test.ts", corpus.clone());
    assert!(owned_findings("frame-cutoffs.test.ts", corpus)
        .findings
        .iter()
        .any(|finding| finding.rule == crate::model::Rule::DuplicateEachRow));
}

/// A singleton needs no pair comparison after its only frame has consumed the allowance.
#[test]
fn singleton_suite_needs_no_comparison_allowance() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("singleton.test.ts");
    let source =
        include_str!("../../../fixtures/oracle/table-cutoff-registration/singleton.test.ts");
    let (corpus, run) =
        read_with_allowances(&path, source, crate::corpus::MAX_TABLE_CASES_PER_FILE, 1);
    assert_record_counts(&corpus, 3, 0);
    assert_eq!(run.tables.comparison_rows_materialized, 0);
    assert_independent_names("singleton.test.ts", corpus.clone());
    let (engine, _) = record_table_fixture(&path, corpus);
    assert_eq!(engine.eligible, 3);
    assert!(!table_causes(&engine).any());
}

/// A known product that cannot fit must not spend frames needed by a later suite.
#[test]
fn oversized_parent_products_preserve_later_comparisons() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("nested-frame-cutoffs.test.ts");
    let source = include_str!(
        "../../../fixtures/oracle/table-cutoff-registration/nested-frame-cutoffs.test.ts"
    );
    fs::write(&path, source).unwrap();
    let mut run = Run::default();
    run.tables.frames_per_declaration = 4;
    let corpus = read_table_fixture(&path, source, &mut run);
    assert_record_counts(&corpus, 6, 2);
    assert_eq!(run.tables.suite_rows_used, 4);
    assert_independent_names("nested-frame-cutoffs.test.ts", corpus.clone());
    assert!(owned_findings("nested-frame-cutoffs.test.ts", corpus)
        .findings
        .iter()
        .any(|finding| finding.rule == crate::model::Rule::DuplicateEachRow));
}

/// A later empty table does not erase an oversized intermediate frame population.
#[test]
fn empty_inner_tables_preserve_later_comparisons() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("empty-inner-frames.test.ts");
    let source = include_str!(
        "../../../fixtures/oracle/table-cutoff-registration/empty-inner-frames.test.ts"
    );
    for counts in [[2, 3, 0], [33, 64, 0], [33, 0, 64], [0, 33, 64]] {
        let arrays = counts.map(|count| format!("[{}]", vec!["1"; count].join(",")));
        let source = source
            .replace("[1, 2])('outer", &format!("{} )('outer", arrays[0]))
            .replace("[1, 2, 3])('middle", &format!("{} )('middle", arrays[1]))
            .replace("[])('empty", &format!("{} )('empty", arrays[2]));
        for cap in [4, 6] {
            fs::write(&path, &source).unwrap();
            let mut run = Run::default();
            run.tables.frames_per_declaration = cap;
            run.tables.suite_rows_used = crate::corpus::table_frames::MAX_FILE_SUITE_FRAMES - 10;
            let corpus = read_table_fixture(&path, &source, &mut run);
            assert_record_counts(&corpus, 4, 0);
            assert_eq!(run.tables.suite_remaining(), 6, "{counts:?}/{cap}");
            assert_independent_names("empty-inner-frames.test.ts", corpus.clone());
            let (engine, _) = record_table_fixture(&path, corpus.clone());
            assert!(!table_causes(&engine).any());
            assert!(owned_findings("empty-inner-frames.test.ts", corpus)
                .findings
                .iter()
                .any(|finding| finding.rule == crate::model::Rule::DuplicateEachRow));
        }
    }
}

/// Erased wrappers preserve collection counts, exact cutoff weight and ordinary findings.
#[test]
fn wrapped_registrations_preserve_cutoff_weight() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("wrapper-work.test.ts");
    let owned =
        include_str!("../../../fixtures/oracle/table-cutoff-registration/wrapper-work.test.ts");
    for suffix in [
        "!".repeat(64),
        " as unknown".repeat(32),
        " satisfies unknown".repeat(32),
    ] {
        let source = owned.replace("))!", &format!(")){suffix}"));
        for cases in [0, 2] {
            let (corpus, _) = read_with_allowances(&path, &source, cases, 16);
            assert_record_counts(
                &corpus,
                if cases == 0 { 3 } else { 4 },
                usize::from(cases == 0),
            );
            assert_independent_names("wrapper-work.test.ts", corpus.clone());
            let (engine, _) = record_table_fixture(&path, corpus);
            assert_eq!(engine.eligible, 4);
            assert_eq!(table_causes(&engine).hit_limits(), cases == 0);
        }
    }
}

/// Loop counts cannot substitute for completion of iterable cells and callback arguments.
#[test]
fn cutoff_loop_inputs_require_completed_evaluation() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("loop-operands.test.ts");
    let owned =
        include_str!("../../../fixtures/oracle/table-cutoff-registration/loop-operands.test.ts");
    for (source, eligible) in [
        (owned.to_owned(), 5),
        (owned.replace("[readRow(), 2]", "[1, 2]"), 10),
        (
            owned
                .replace("[readRow(), 2]", "[1, 2]")
                .replace("});", "}, readRow());"),
            10,
        ),
        (
            owned
                .replace("[readRow(), 2]", "[1, 2]")
                .replace("[1, 2].forEach(", "([1, 2].forEach)!(")
                .replace("[1, 2].map(", "([1, 2].map)!("),
            10,
        ),
    ] {
        let (corpus, _) = read_with_allowances(&path, &source, 0, 16);
        assert_record_counts(&corpus, 5, 3);
        assert_independent_names("loop-operands.test.ts", corpus.clone());
        let (engine, _) = record_table_fixture(&path, corpus);
        assert_eq!(engine.eligible, eligible, "{source}");
        assert!(table_causes(&engine).failed_reads() && table_causes(&engine).hit_limits());
    }
    let healthy = owned.replace("[readRow(), 2]", "[1, 2]");
    let first = healthy.find("for (const item").unwrap();
    let second = healthy.find("[1, 2].forEach").unwrap();
    let third = healthy.find("[1, 2].map").unwrap();
    let controls = healthy.find("test('independent'").unwrap();
    for body in [
        &healthy[first..second],
        &healthy[second..third],
        &healthy[third..controls],
    ] {
        for unknown in [false, true] {
            let body = if unknown {
                body.replace("of [1, 2]", "of [readRow(), 2]")
                    .replace("});", "}, readRow());")
                    .replace("\n})", "\n}, readRow())")
            } else {
                body.to_owned()
            };
            let source = format!("{}{}{}", &healthy[..first], body, &healthy[controls..]);
            let (corpus, _) = read_with_allowances(&path, &source, 0, 16);
            assert_record_counts(&corpus, 3, 1);
            assert_independent_names("loop-operands.test.ts", corpus.clone());
            let (engine, _) = record_table_fixture(&path, corpus);
            assert_eq!(engine.eligible, if unknown { 3 } else { 8 }, "{source}");
        }
    }
}

/// A local visit cap preserves later markers, whose preceding call remains unproved.
#[test]
fn local_operand_limits_preserve_later_weights() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("local-proof-cutoff.test.ts");
    let source = include_str!(
        "../../../fixtures/oracle/table-cutoff-registration/local-proof-cutoff.test.ts"
    );
    let (corpus, run) = read_with_allowances(&path, source, 0, 16);
    assert_record_counts(&corpus, 4, 2);
    assert!(run.tables.operand_work_left > 0);
    assert_independent_names("local-proof-cutoff.test.ts", corpus.clone());
    let (engine, _) = record_table_fixture(&path, corpus);
    assert_eq!(engine.eligible, 4);
    assert!(table_causes(&engine).failed_reads() && table_causes(&engine).hit_limits());
}

/// Unknown parent rows preserve their read refusal without inventing a case-limit event.
#[test]
fn unread_parent_populations_do_not_exhaust_cases() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("unknown-parent-population.test.ts");
    let owned = include_str!(
        "../../../fixtures/oracle/table-cutoff-registration/unknown-parent-population.test.ts"
    );
    for (source, records, refused) in [
        (owned.to_owned(), 4, 2),
        (
            owned
                .replace("describe.each([1, 2])('known %i', () => {\n", "")
                .replace("\n})\ntest('independent'", "\ntest('independent'"),
            3,
            1,
        ),
    ] {
        let (corpus, _) = read_with_allowances(&path, &source, 0, 16);
        assert_record_counts(&corpus, records, refused);
        assert_independent_names("unknown-parent-population.test.ts", corpus.clone());
        let (engine, _) = record_table_fixture(&path, corpus);
        assert!(table_causes(&engine).failed_reads());
        assert!(!table_causes(&engine).hit_limits());
    }
}

/// A disabled row rule needs child frames but no comparison rows or comparison-limit event.
#[test]
fn disabled_row_rule_preserves_comparison_allowance() {
    use crate::model::{Rule, Severity};
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("comparison-selection.test.ts");
    let source = include_str!(
        "../../../fixtures/oracle/table-cutoff-registration/comparison-selection.test.ts"
    );
    for enabled in [false, true] {
        for frames in [4, 2] {
            let mut config =
                crate::config::Config::load(root.path(), crate::config::ConfigOverrides::default())
                    .unwrap();
            config.rules.insert(
                Rule::DuplicateEachRow,
                if enabled {
                    Severity::Error
                } else {
                    Severity::Off
                },
            );
            fs::write(&path, source).unwrap();
            let mut run = Run::default();
            run.tables.cases_used = crate::corpus::MAX_TABLE_CASES_PER_FILE - 2;
            run.tables.suite_rows_used =
                crate::corpus::table_frames::MAX_FILE_SUITE_FRAMES - frames;
            let mut setting = Setting::vitest5(root.path());
            setting.compare_suite_rows = config.severity(Rule::DuplicateEachRow) != Severity::Off;
            let parsed =
                crate::lang::parse_project(&path, source, &run.sources, root.path()).unwrap();
            let corpus = super::super::read_parsed(
                crate::corpus::runners::Module {
                    path: &path,
                    source,
                    parsed: &parsed,
                },
                setting,
                &mut run,
                None,
            )
            .unwrap();
            assert_record_counts(&corpus, 4, 0);
            assert_independent_names("comparison-selection.test.ts", corpus.clone());
            let outcome = crate::rules::run_with_hooks(
                &[(path.clone(), corpus.tests.clone())],
                &[(path.clone(), corpus.suites.clone())],
                &[(path.clone(), corpus.hooks.clone())],
                &config,
                &[],
            );
            assert_eq!(
                outcome
                    .findings
                    .iter()
                    .any(|finding| finding.rule == Rule::DuplicateEachRow),
                enabled && frames == 4
            );
            assert_eq!(
                run.tables.comparison_rows_materialized,
                usize::from(enabled && frames == 4) * 2
            );
            let (engine, _) = record_table_fixture(&path, corpus);
            assert_eq!(table_causes(&engine).hit_limits(), enabled && frames == 2);
        }
    }
}

/// A shallow module above the former syntax cutoff retains exact skipped-row weights.
#[test]
fn shallow_module_syntax_retains_skipped_weights() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("case.test.ts");
    let source = include_str!("../../../fixtures/oracle/module-syntax-width/case.test.ts");
    let (corpus, _) = read_with_allowances(&path, source, 0, 16);
    assert_eq!(corpus.tests.len(), 3);
    assert_record_counts(&corpus, 3, 1);
    assert_independent_names("case.test.ts", corpus.clone());
    let (engine, _) = record_table_fixture(&path, corpus);
    assert_eq!(engine.eligible, 4);
}

/// Skipped table populations depend on shared data facts, not materialized scalar values.
#[test]
fn wide_table_data_retains_skipped_weights() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("case.test.ts");
    let source = include_str!("../../../fixtures/oracle/table-data-width/case.test.ts");
    assert_eq!(skipped_data_population(&path, source), 258);
}

/// Repeated scalar text keeps skipped registration uncertain without losing independent findings.
#[test]
fn table_data_text_bound_preserves_uncertainty() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("text.test.ts");
    let source = include_str!("../../../fixtures/oracle/table-data-width/text.test.ts");
    assert_eq!(skipped_data_population(&path, source), 3);
}

/// A local dense-data refusal must not hide previously proved sparse registration weights.
#[test]
fn table_data_sparse_fallback_retains_weights() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("case.test.ts");
    for slots in [4095, 4096, 8192] {
        let source = wide_data_source(&format!("[1,{}2]", ",".repeat(slots - 2)), "");
        assert_eq!(skipped_data_population(&path, &source), 4, "{slots}");
    }
}

/// Early holes leave source work for the unchanged sparse-row value proof.
#[test]
fn table_data_sparse_slot_work_preserves_population() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("case.test.ts");
    for (rows, slots) in [(6, 3400), (6, 3450), (3, 6900)] {
        let row = format!("[1,{}2]", ",".repeat(slots - 2));
        let source = wide_data_source(&format!("[{}]", vec![row; rows].join(",")), "")
            .replace("test.each(", "test.for(");
        assert_eq!(
            skipped_data_population(&path, &source),
            rows + 2,
            "{rows}/{slots}"
        );
    }
}

/// Existing sparse proofs retain the complete source allowance before a new admission runs.
#[test]
fn table_data_legacy_route_retains_work_boundary() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("case.test.ts");
    for prefix in [0, 100, 200] {
        let mut rows = Vec::new();
        for row in 0..6 {
            let mut cells = vec![""; if row == 5 { 3580 } else { 3578 }];
            if row == 5 {
                cells[..prefix].fill("1");
            }
            rows.push(format!("[{},]", cells.join(",")));
        }
        let source = wide_data_source(&format!("[{}]", rows.join(",")), "")
            .replace("test.each(", "test.for(");
        assert_eq!(skipped_data_population(&path, &source), 8, "{prefix}");
    }
}

/// Wide tagged cells do not prove title traversal; narrow supported cells retain their reader.
#[test]
fn table_data_tagged_title_keeps_uncertainty() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("case.test.ts");
    let owned = include_str!("../../../fixtures/oracle/table-data-tagged-title/case.test.ts");
    for title in [
        "$value.map.caller",
        "$value.constructor.arguments",
        "$value",
    ] {
        let source = owned.replace("$value.map.caller", title);
        assert_eq!(skipped_data_population(&path, &source), 3, "{title}");
    }
    let start = owned.find("${[").unwrap() + 2;
    let end = start + owned[start..].find("]}").unwrap() + 1;
    let source = owned
        .replace(&owned[start..end], "[1]")
        .replace("$value.map.caller", "$value");
    assert_eq!(skipped_data_population(&path, &source), 4);
}

/// An unproved executable fixture receiver prevents an exact skipped registration population.
#[test]
fn table_data_fixture_refusal_keeps_placeholder() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("case.test.ts");
    for outer in [2, 257] {
        let source = fixture_data_source(outer);
        let (corpus, _) = read_with_allowances(&path, &source, 0, 16);
        assert_record_counts(&corpus, 3, 3);
        assert!(corpus
            .tests
            .iter()
            .all(|case| case.exclusion == Some(Exclusion::UnreadableFixture)));
        let (engine, _) = record_table_fixture(&path, corpus);
        assert_eq!(engine.eligible, 3, "{outer}");
        assert!(table_causes(&engine).hit_limits() && table_causes(&engine).failed_reads());
    }
}

/// The same owned fixture without the unproved builder retains the new data admission.
#[test]
fn table_data_fixture_control_retains_population() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("case.test.ts");
    for outer in [2, 257] {
        let source = fixture_data_source(outer).replace("test.extend(null)", "test");
        assert_eq!(skipped_data_population(&path, &source), outer * 256 + 2);
    }
}

/// A literal overload is not proof that an executable fixture receiver completes.
#[test]
fn table_data_fixture_overload_keeps_placeholder() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("case.test.ts");
    let source = fixture_data_source(2).replace("test.extend(null)", "test.extend(null, 0)");
    assert_eq!(skipped_data_population(&path, &source), 3);
}

/// A sole builder invocation is still not an array-table factory in a capped suite.
#[test]
fn table_data_fixture_single_builder_keeps_placeholder() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("case.test.ts");
    let source = fixture_data_source(2).replace("test.extend(null).each(", "test.extend(null,");
    let (corpus, _) = read_with_allowances(&path, &source, 0, 0);
    assert_record_counts(&corpus, 3, 1);
    assert_independent_names("case.test.ts", corpus.clone());
    let (engine, _) = record_table_fixture(&path, corpus);
    assert_eq!(engine.eligible, 3);
    assert!(table_causes(&engine).hit_limits() && table_causes(&engine).failed_reads());
}

/// Fixture operations in deferred test bodies do not alter completed registration counts.
#[test]
fn table_data_fixture_test_time_retains_population() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("case.test.ts");
    let source = wide_data_source("[1,2]", "").replace("expect(1).toBe(1)", "test.extend(null)");
    let (corpus, _) = read_with_allowances(&path, &source, 0, 16);
    assert_record_counts(&corpus, 3, 3);
    let (engine, _) = record_table_fixture(&path, corpus);
    assert_eq!(engine.eligible, 4);
    assert!(table_causes(&engine).hit_limits() && table_causes(&engine).failed_reads());
}

/// Nest the permanent numeric table behind a builder without changing its body or controls.
fn fixture_data_source(outer: usize) -> String {
    let owned = include_str!("../../../fixtures/oracle/table-data-width/case.test.ts");
    let start = owned.find("test.each(").unwrap();
    let end = owned.find("test('independent'").unwrap();
    let rows = vec!["1"; outer].join(",");
    format!(
        "{}describe.each([{rows}])('outer %i',()=>{{{}}})\n{}",
        owned[..start].replace("expect, test", "describe, expect, test"),
        owned[start..end].replace("test.each(", "test.extend(null).each("),
        &owned[end..]
    )
}

/// Check capped record counts, independent findings and uncertainty before returning population.
fn skipped_data_population(path: &std::path::Path, source: &str) -> usize {
    let (corpus, _) = read_with_allowances(path, source, 0, 16);
    assert_record_counts(&corpus, 3, 1);
    let name = path.file_name().unwrap().to_str().unwrap();
    assert_independent_names(name, corpus.clone());
    let (engine, _) = record_table_fixture(path, corpus);
    assert!(table_causes(&engine).hit_limits() && table_causes(&engine).failed_reads());
    engine.eligible
}

/// Vary table data while keeping the owned registration and independent controls identical.
fn wide_data_source(input: &str, setup: &str) -> String {
    let owned = include_str!("../../../fixtures/oracle/table-data-width/case.test.ts");
    let start = owned.find("test.each([").unwrap();
    let end = owned.find("])('row %i'").unwrap() + 2;
    format!(
        "{}{setup}test.each({input}){}",
        &owned[..start],
        &owned[end..]
    )
}

/// Data width, scalar bindings and nested arrays retain weights; opaque cells retain uncertainty.
#[test]
fn wide_table_data_varies_cells_and_registration_forms() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("case.test.ts");
    for width in [255, 256, 512] {
        for (cell, setup, supported) in [
            ("1", "", true),
            ("'text'", "", true),
            ("null", "", true),
            ("[1]", "", true),
            ("scalar", "const scalar=1;", true),
            ("alias", "const scalar=1; const alias=scalar;", true),
            ("scalar", "const scalar=[1];", false),
            ("scalar", "let scalar=1;", false),
            ("{}", "", false),
            ("()=>1", "", false),
            ("read()", "function read(){return 1}", false),
        ] {
            let input = format!("[{}]", vec![cell; width].join(","));
            let source = wide_data_source(&input, setup);
            for method in ["each", "for"] {
                let source = source.replace("test.each(", &format!("test.{method}("));
                assert_eq!(
                    skipped_data_population(&path, &source),
                    if supported { width + 2 } else { 3 },
                    "{width}/{cell}/{method}"
                );
            }
        }
    }
}

/// Wrappers and enclosing suite frames consume the same data fact; exhaustion stays conservative.
#[test]
fn wide_table_data_shares_suite_and_work_boundaries() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("case.test.ts");
    let rows = format!("[{}]", vec!["1"; 256].join(","));
    let owned = wide_data_source(&format!("({rows} as const)!"), "export type Row=number;");
    let suite = owned
        .replace("expect, test", "describe, expect, test")
        .replace("test.each(", "describe.each(")
        .replace(
            "value => expect(value).toBe(value)",
            "value => { test('child', () => expect(value).toBe(value)) }",
        );
    for (source, frames) in [(owned, 16), (suite, 0)] {
        for work in [0, 65_536] {
            fs::write(&path, &source).unwrap();
            let mut run = Run::default();
            run.tables.cases_used = crate::corpus::MAX_TABLE_CASES_PER_FILE;
            run.tables.suite_rows_used =
                crate::corpus::table_frames::MAX_FILE_SUITE_FRAMES - frames;
            run.tables.operand_work_left = work;
            let corpus = read_table_fixture(&path, &source, &mut run);
            assert_record_counts(&corpus, 3, 1);
            assert_independent_names("case.test.ts", corpus.clone());
            let (engine, _) = record_table_fixture(&path, corpus);
            assert_eq!(
                engine.eligible,
                if work == 0 { 3 } else { 258 },
                "work={work}/frames={frames}"
            );
            assert!(table_causes(&engine).failed_reads() && table_causes(&engine).hit_limits());
        }
    }
}

/// Name-diagnostic exhaustion preserves one uncertain marker and independent findings.
#[test]
fn shallow_module_syntax_bounds_diagnostic_weights() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("case.test.ts");
    let owned = include_str!("../../../fixtures/oracle/module-syntax-width/case.test.ts");
    let assignment = include_str!(
        "../../../tests/fixtures/conditional-namespace-load/typescript-export-assignment.txt"
    );
    let cases = [4, 128, 1024].map(|width| {
        let name = "n".repeat(width);
        (
            format!("const {name}=1;{owned}"),
            if width < 1024 { 4 } else { 3 },
        )
    });
    for (source, eligible) in cases.into_iter().chain([
        (format!("type Item=!string;{owned}"), 3),
        (format!("import {{}} from 'vitest';{assignment}{owned}"), 3),
        (format!("export type Item=number;{owned}"), 4),
    ]) {
        let parsed = crate::lang::parse(&path, &source).unwrap();
        assert_eq!(parsed.module_syntax_proved, eligible == 4);
        let (corpus, _) = read_with_allowances(&path, &source, 0, 16);
        assert_record_counts(&corpus, 3, 1);
        assert_independent_names("case.test.ts", corpus.clone());
        let (engine, _) = record_table_fixture(&path, corpus);
        assert_eq!(engine.eligible, eligible);
    }
}

/// Global test scripts keep uncertain populations unless their strict mode is established.
#[test]
fn shallow_module_syntax_bounds_globals_weights() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("case.test.js");
    let owned = include_str!("../../../fixtures/oracle/module-syntax-width/case.test.ts")
        .replace("import { expect, test } from 'vitest'", "")
        .replace("test.each([1, 2])!", "test.each([1, 2])");
    let invalid =
        include_str!("../../../tests/fixtures/conditional-namespace-load/sloppy-only-with.txt");
    let await_binding =
        include_str!("../../../tests/fixtures/conditional-namespace-load/sloppy-await-binding.txt")
            .trim();
    for (prefix, suffix, eligible) in [
        ("'use strict';", await_binding, 3),
        ("", invalid, 3),
        ("'use strict';", "", 3),
        ("", "", 3),
        ("import {} from 'vitest';", "", 4),
    ] {
        let source = format!("{prefix}{owned}{suffix}");
        fs::write(&path, &source).unwrap();
        let mut run = Run::default();
        run.tables.cases_used = crate::corpus::MAX_TABLE_CASES_PER_FILE;
        let parsed = crate::lang::parse_project(&path, &source, &run.sources, root.path()).unwrap();
        let setting = Setting {
            globals: true,
            ..Setting::vitest5(root.path())
        };
        let corpus = super::super::read_parsed(
            crate::corpus::runners::Module {
                path: &path,
                source: &source,
                parsed: &parsed,
            },
            setting,
            &mut run,
            None,
        )
        .unwrap();
        assert_record_counts(&corpus, 3, 1);
        assert_independent_names("case.test.js", corpus.clone());
        let (engine, _) = record_table_fixture(&path, corpus);
        assert_eq!(engine.eligible, eligible);
    }
}

/// Erased wrappers retain weights; unproved module syntax retains a conservative marker.
#[test]
fn transparent_callees_share_cutoff_completion() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("transparent-callee.test.ts");
    let owned = include_str!(
        "../../../fixtures/oracle/table-cutoff-registration/transparent-callee.test.ts"
    );
    for callee in [
        "test.each([1, 2])",
        "test.each([1, 2])!",
        "(test.each([1, 2]) as any)",
        "(test.each([1, 2]) satisfies unknown)",
        "(test!).each([1, 2])",
        "test.for([1, 2])!",
    ] {
        let source = owned.replace("test.each([1, 2])!", callee);
        for (prefix, eligible) in [
            (String::new(), 4),
            ("0;\n".repeat(512), 4),
            ("0;\n".repeat(4096), 3),
        ] {
            let (corpus, _) = read_with_allowances(&path, &format!("{prefix}{source}"), 0, 16);
            assert_eq!(
                corpus.tests.len(),
                3,
                "callee={callee}, large={}",
                !prefix.is_empty()
            );
            assert_record_counts(&corpus, 3, 1);
            assert_independent_names("transparent-callee.test.ts", corpus.clone());
            let (engine, _) = record_table_fixture(&path, corpus);
            assert_eq!(engine.eligible, eligible, "{callee}");
        }
    }
}

/// Observe one owned fixture both before and after its relevant allowance is exhausted.
fn assert_cutoff_keeps_reads(name: &str, source: &str, frames: bool, full_count: usize) {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join(name);
    fs::write(&path, source).unwrap();
    for exhausted in [false, true] {
        let mut run = Run::default();
        if exhausted {
            if frames {
                run.tables.suite_rows_used = crate::corpus::table_frames::MAX_FILE_SUITE_FRAMES;
            } else {
                run.tables.cases_used = crate::corpus::MAX_TABLE_CASES_PER_FILE;
            }
        }
        let corpus = read_table_fixture(&path, source, &mut run);
        assert_eq!(corpus.tests.len(), if exhausted { 3 } else { full_count });
        assert_independent_names(name, corpus.clone());
        let (engine, _) = record_table_fixture(&path, corpus);
        assert_eq!(engine.eligible, if exhausted { 3 } else { full_count });
        let causes = table_causes(&engine);
        assert!(causes.failed_reads(), "{name}, exhausted={exhausted}");
        assert_eq!(causes.hit_limits(), exhausted, "{name}");
    }
}

/// A suite's known count does not establish the readability of its omitted cells.
#[test]
fn cutoff_keeps_suite_cell_read_failure() {
    assert_cutoff_keeps_reads(
        "suite-cell.test.ts",
        include_str!("../../../fixtures/oracle/table-cutoff-reads/suite-cell.test.ts"),
        true,
        3,
    );
}

/// A tagged callback's valid pattern does not establish the readability of its cells.
#[test]
fn cutoff_keeps_tagged_cell_read_failure() {
    assert_cutoff_keeps_reads(
        "tagged-cell.test.ts",
        include_str!("../../../fixtures/oracle/table-cutoff-reads/tagged-cell.test.ts"),
        false,
        3,
    );
}

/// A readable first frame does not establish the readability of all later titles.
#[test]
fn cutoff_keeps_later_frame_read_failure() {
    assert_cutoff_keeps_reads(
        "later-frame.test.ts",
        include_str!("../../../fixtures/oracle/table-cutoff-reads/later-frame.test.ts"),
        false,
        4,
    );
}

/// Vary both allowances, retaining a complete positive control and both strict cutoff modes.
#[test]
fn readable_cutoffs_report_both_read_uncertainty_and_limits() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("readable.test.ts");
    let source = include_str!("../../../fixtures/oracle/table-cutoff-reads/readable.test.ts");
    fs::write(&path, source).unwrap();
    for cases in [0, 1, 2, 3, 8] {
        for frames in [0, 1, 2, 3, 4, 8] {
            let mut run = Run::default();
            run.tables.cases_used = crate::corpus::MAX_TABLE_CASES_PER_FILE - cases;
            run.tables.suite_rows_used =
                crate::corpus::table_frames::MAX_FILE_SUITE_FRAMES - frames;
            let corpus = read_table_fixture(&path, source, &mut run);
            assert_eq!(
                corpus.tests.len(),
                if cases < 2 || frames < 2 { 4 } else { 5 }
            );
            assert_independent_names("readable.test.ts", corpus.clone());
            let (engine, partial) = record_table_fixture(&path, corpus);
            assert!(!partial);
            assert_eq!(engine.eligible, if cases < 2 || frames < 2 { 4 } else { 5 });
            let causes = table_causes(&engine);
            // This dynamic child title prevents a whole-suite claim, so only its two
            // enclosing frames and the three executable table cases consume allowances.
            let limited = cases < 3 || frames < 2;
            assert_eq!(
                causes.failed_reads(),
                limited,
                "cases={cases}, frames={frames}"
            );
            assert_eq!(
                causes.hit_limits(),
                limited,
                "cases={cases}, frames={frames}"
            );
            assert_eq!(causes.any(), limited, "cases={cases}, frames={frames}");
        }
    }
}

/// Any missing factor keeps one unresolved marker beside the two independent controls.
fn assert_unweighted_cutoff(path: &Path, source: &str, cases: usize, frames: usize) {
    let (corpus, _) = read_with_allowances(path, source, cases, frames);
    assert_record_counts(&corpus, 3, 1);
    let (engine, _) = record_table_fixture(path, corpus.clone());
    assert_eq!(
        engine.eligible, 3,
        "cases={cases}, frames={frames}: {source}"
    );
    assert_independent_names(path.file_name().unwrap().to_str().unwrap(), corpus);
    let causes = table_causes(&engine);
    assert!(causes.failed_reads() && causes.hit_limits());
}

/// A literal count cannot multiply cases whose registration path remains unproved.
#[test]
fn capped_populations_require_a_proved_registration_path() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("conditional.test.ts");
    let owned =
        include_str!("../../../fixtures/oracle/table-cutoff-registration/conditional.test.ts");
    let registration = "test.each([1, 2, 3])('row %i', value => expect(value).toBe(1))";
    let variants = [
        format!("if (globalThis.enabled) {{ {registration} }}"),
        format!("globalThis.enabled && ({registration})"),
        format!("try {{ {registration} }} catch (error) {{}}"),
        format!("function unused() {{ {registration} }}"),
        format!("for (const item of globalThis.rows) {{ {registration} }}"),
        format!(
            "outer: for (const item of [1, 2]) {{ for (const nested of [1]) {{ break outer; }} {registration} }}"
        ),
        format!(
            "describe.each([1,2,3])('suite', () => {{ if (globalThis.enabled) {{ {registration} }} }})"
        ),
        format!(
            "describe.each([1,2,3])('suite', () => {{ if (globalThis.enabled) return; {registration} }})"
        ),
    ];
    let sources = std::iter::once(owned.to_owned()).chain(variants.map(|body| {
        format!("import {{ describe, test, expect }} from 'vitest'; {body}; test('independent', () => expect(1).toBe(1)); test('independent', () => expect(2).toBe(2));")
    }));
    for source in sources {
        assert_unweighted_cutoff(&path, &source, 0, 0);
    }
}

/// A known child table cannot weight an unread enclosing population at a cutoff.
#[test]
fn capped_populations_require_proved_enclosing_rows() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("unread-parent.test.ts");
    let source =
        include_str!("../../../fixtures/oracle/table-cutoff-registration/unread-parent.test.ts");
    for (frames, cases) in [(0, 0), (0, 16), (16, 0)] {
        assert_unweighted_cutoff(&path, source, cases, frames);
    }
}

/// Count-only hook discovery preserves real pairs and omits callbacks of empty tables.
#[test]
fn count_only_hook_population_keeps_final_findings() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("hooks.test.ts");
    let owned = include_str!("../../../fixtures/oracle/table-cutoff-registration/hooks.test.ts");
    for (rows, count) in [("[]", 0), ("[1]", 1), ("[1, 2]", 2)] {
        let source = owned.replace("[1, 2]", rows);
        fs::write(&path, &source).unwrap();
        let corpus = read_table_fixture(&path, &source, &mut Run::default());
        assert_eq!(corpus.tests.len(), count + 2);
        assert_independent_names("hooks.test.ts", corpus.clone());
        let findings = owned_findings("hooks.test.ts", corpus).findings;
        assert_eq!(
            findings
                .iter()
                .filter(|finding| finding.rule == crate::model::Rule::RedundantHook)
                .count(),
            usize::from(count > 0)
        );
    }
}

/// Every population factor must be proved before weighting a cutoff marker.
#[test]
fn capped_populations_require_proved_child_rows() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("unread-child.test.ts");
    let owned =
        include_str!("../../../fixtures/oracle/table-cutoff-registration/unread-child.test.ts");
    for source in [
        owned.to_owned(),
        owned.replace("for (const item of [1, 2, 3])", "for (const item of [1])"),
    ] {
        assert_unweighted_cutoff(&path, &source, crate::corpus::MAX_TABLE_CASES_PER_FILE, 0);
    }
}

/// Empty or excluded children never license row payload allocation for suite comparison.
#[test]
fn refused_comparisons_do_not_materialize_suite_rows() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("empty-comparisons.test.ts");
    let source = include_str!(
        "../../../fixtures/oracle/table-cutoff-registration/empty-comparisons.test.ts"
    );
    fs::write(&path, source).unwrap();
    let mut run = Run::default();
    let corpus = read_table_fixture(&path, source, &mut run);
    assert_eq!(corpus.tests.len(), 4);
    assert_eq!(
        corpus
            .tests
            .iter()
            .filter(|case| case.exclusion.is_some())
            .count(),
        2
    );
    assert_eq!(run.tables.comparison_rows_materialized, 0);
    assert_independent_names("empty-comparisons.test.ts", corpus);
}

/// Callback binding is part of proving that every enclosing row registers its children.
#[test]
fn capped_populations_require_proved_callback_entry() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("callback-entry.test.ts");
    let source = include_str!("../../../tests/fixtures/table-allowance/callback-entry.test.ts");
    for (cases, frames) in [(0, 0), (0, 16), (16, 0)] {
        assert_unweighted_cutoff(&path, source, cases, frames);
    }
}

/// A loop's literal length cannot prove that destructuring or assignment enters its body.
#[test]
fn capped_populations_require_proved_loop_binding() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("loop-binding.test.ts");
    let owned = include_str!("../../../tests/fixtures/table-allowance/loop-binding.test.ts");
    for binding in [
        "const { x } of [{ x: 1 }, null]",
        "let { x } of [{ x: 1 }, null]",
        "const [x] of [[1], null]",
        "var x of [1, 2]",
        "unbound of [1, 2]",
        "globalThis.value of [1, 2]",
    ] {
        let source = owned.replace("const { x } of [{ x: 1 }, null]", binding);
        for (cases, frames) in [(0, 0), (0, 16)] {
            assert_unweighted_cutoff(&path, &source, cases, frames);
        }
    }
    for binding in ["const x of [1, 2]", "let x of [1, 2]"] {
        let source = owned.replace("const { x } of [{ x: 1 }, null]", binding);
        fs::write(&path, &source).unwrap();
        let mut run = Run::default();
        run.tables.cases_used = crate::corpus::MAX_TABLE_CASES_PER_FILE;
        let corpus = read_table_fixture(&path, &source, &mut run);
        assert_eq!(corpus.tests.len(), 3);
        assert_independent_names("loop-binding.test.ts", corpus.clone());
        let (engine, _) = record_table_fixture(&path, corpus);
        assert_eq!(engine.eligible, 8);
        assert!(table_causes(&engine).failed_reads() && table_causes(&engine).hit_limits());
    }
}

/// Inert loop completion preserves the first weight; later registrations remain unproved.
#[test]
fn capped_populations_survive_unrelated_loop_exits() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("loop-exits.test.ts");
    let source =
        include_str!("../../../fixtures/oracle/table-cutoff-registration/loop-exits.test.ts");
    fs::write(&path, source).unwrap();
    let mut run = Run::default();
    run.tables.cases_used = crate::corpus::MAX_TABLE_CASES_PER_FILE;
    let corpus = read_table_fixture(&path, source, &mut run);
    assert_eq!(corpus.tests.len(), 7);
    assert_independent_names("loop-exits.test.ts", corpus.clone());
    let (engine, _) = record_table_fixture(&path, corpus);
    assert_eq!(engine.eligible, 7);
    assert!(table_causes(&engine).failed_reads());
}

/// A child known not to fit spends no frames that a later small suite needs.
#[test]
fn oversized_children_preserve_later_suite_frames() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("oversized-child.test.ts");
    let source =
        include_str!("../../../fixtures/oracle/table-cutoff-registration/oversized-child.test.ts");
    fs::write(&path, source).unwrap();
    let mut run = Run::default();
    run.tables.cases_used = crate::corpus::MAX_TABLE_CASES_PER_FILE - 2;
    run.tables.suite_rows_used = crate::corpus::table_frames::MAX_FILE_SUITE_FRAMES - 6;
    let corpus = read_table_fixture(&path, source, &mut run);
    assert_eq!(corpus.tests.len(), 7);
    assert_eq!(
        corpus
            .tests
            .iter()
            .filter(|case| case.exclusion.is_some())
            .count(),
        3
    );
    assert_independent_names("oversized-child.test.ts", corpus.clone());
    let (engine, _) = record_table_fixture(&path, corpus);
    // Other registrations in the repeated body have unproved completion.
    assert_eq!(engine.eligible, 7);
    assert!(table_causes(&engine).hit_limits());
}

/// Module-owned comparison payloads are constructed once, while every frame is charged.
#[test]
fn suite_comparisons_reuse_rows_across_parent_frames() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("nested-comparisons.test.ts");
    let source = include_str!(
        "../../../fixtures/oracle/table-cutoff-registration/nested-comparisons.test.ts"
    );
    for (rows, count) in [("[1]", 1), ("[1, 2]", 2), ("[1, 2, 3]", 3)] {
        let source = source.replace("[1, 2, 3]", rows);
        fs::write(&path, &source).unwrap();
        let mut run = Run::default();
        let corpus = read_table_fixture(&path, &source, &mut run);
        assert_eq!(corpus.tests.len(), count * 2 + 2);
        assert_eq!(
            run.tables.comparison_rows_materialized,
            if count == 1 { 2 } else { count + 2 }
        );
        assert_independent_names("nested-comparisons.test.ts", corpus.clone());
        let (engine, _) = record_table_fixture(&path, corpus);
        assert_eq!(engine.eligible, count * 2 + 2);
        assert!(!table_causes(&engine).any());
    }
    fs::write(&path, source).unwrap();
    let mut run = Run::default();
    run.tables.suite_rows_used = crate::corpus::table_frames::MAX_FILE_SUITE_FRAMES - 20;
    let corpus = read_table_fixture(&path, source, &mut run);
    assert_eq!(corpus.tests.len(), 8);
    assert_eq!(run.tables.comparison_rows_materialized, 3);
    assert_independent_names("nested-comparisons.test.ts", corpus.clone());
    let (engine, _) = record_table_fixture(&path, corpus);
    assert_eq!(engine.eligible, 8);
    let causes = table_causes(&engine);
    assert!(causes.failed_reads() && causes.hit_limits());
}
