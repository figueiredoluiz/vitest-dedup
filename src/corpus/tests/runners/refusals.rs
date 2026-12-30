//! Opaque invocation controls and preservation of independent registrations.

use super::*;

/// A dynamic import leaves a stored builder unresolved while the static control stays comparable.
#[test]
fn stored_sequence_unknown_receiver_reports_incomplete_analysis() {
    let neutral = include_str!("../../../../fixtures/oracle/stored-builder-routes/neutral.ts");
    let replace =
        include_str!("../../../../fixtures/oracle/stored-builder-routes/replace-extend.ts");
    for (name, source, expected) in [
        (
            "sequence--neutral-dynamic-import.test.ts",
            include_str!(
                "../../../../fixtures/oracle/stored-builder-routes/sequence--neutral-dynamic-import.test.ts"
            ),
            &[Exclusion::RegisteredElsewhere][..],
        ),
        (
            "sequence--neutral-import.test.ts",
            include_str!(
                "../../../../fixtures/oracle/stored-builder-routes/sequence--neutral-import.test.ts"
            ),
            &[][..],
        ),
        (
            "sequence--replacing-dynamic-import.test.ts",
            include_str!(
                "../../../../fixtures/oracle/stored-builder-routes/sequence--replacing-dynamic-import.test.ts"
            ),
            &[Exclusion::RegisteredElsewhere][..],
        ),
    ] {
        let corpus = corpora(
            &[
                ("neutral.ts", neutral),
                ("replace-extend.ts", replace),
                (name, source),
            ],
            &[name],
        )
        .remove(0);
        assert_stored_sequence_outcome(corpus, name, 3, expected, ["direct left", "direct right"]);
    }
}

/// An empty stored builder has an ordinary callback, including its effects on sibling tests.
#[test]
fn stored_sequence_empty_builder_preserves_independent_duplicates() {
    for (name, source, count, order_dependent, pair) in [
        (
            "sequence--control.test.ts",
            include_str!(
                "../../../../fixtures/oracle/stored-builder-routes/sequence--control.test.ts"
            ),
            3,
            0,
            ["direct left", "direct right"],
        ),
        (
            "shared-state.test.ts",
            include_str!(
                "../../../../fixtures/oracle/stored-sequence-registration/shared-state.test.ts"
            ),
            5,
            2,
            ["independent left", "independent right"],
        ),
    ] {
        let corpus = corpora(&[(name, source)], &[name]).remove(0);
        let excluded = vec![Exclusion::OrderDependentState; order_dependent];
        assert_stored_sequence_outcome(corpus, name, count, &excluded, pair);
    }
}

/// A stored-builder outcome pins the inventory, exact exclusions and independent duplicate.
fn assert_stored_sequence_outcome(
    corpus: FileCorpus,
    name: &str,
    count: usize,
    expected: &[Exclusion],
    pair: [&str; 2],
) {
    assert_eq!(corpus.tests.len(), count, "{name}");
    let excluded: Vec<_> = corpus
        .tests
        .iter()
        .filter_map(|case| case.exclusion)
        .collect();
    assert_eq!(excluded, expected, "{name}");
    let findings = findings_in(corpus, name);
    assert_eq!(findings.len(), 1, "{name}: {findings:?}");
    assert_eq!(findings[0].rule, Rule::DuplicateTest);
    assert_eq!(findings[0].titles, pair);
}

/// A configured fixture retains the opaque scope effect of its selected builder.
#[test]
fn stored_sequence_nonempty_fixture_remains_unproved() {
    let name = "nonempty.test.ts";
    let source =
        include_str!("../../../../fixtures/oracle/stored-sequence-registration/nonempty.test.ts");
    let corpus = corpora(&[(name, source)], &[name]).remove(0);
    assert_eq!(corpus.tests.len(), 3);
    assert_eq!(
        corpus
            .tests
            .iter()
            .filter(|case| case.exclusion == Some(Exclusion::UnprovedRunner))
            .count(),
        2
    );
    assert!(findings_in(corpus, name).is_empty());
}

/// A refused root runner cannot yield a false duplicate while an independent file still can.
#[test]
fn permanent_refusal_control_withholds_the_scope_and_retains_independent_work() {
    let mut corpora = corpora(
        &[
            (
                "helper.ts",
                include_str!(
                    "../../../../fixtures/recall/runner-unproved-scope-retention/helper.ts"
                ),
            ),
            (
                "unsafe.test.ts",
                include_str!(
                    "../../../../fixtures/recall/runner-unproved-scope-retention/unsafe.test.ts"
                ),
            ),
            (
                "safe.test.ts",
                include_str!(
                    "../../../../fixtures/recall/runner-unproved-scope-retention/safe.test.ts"
                ),
            ),
        ],
        &["unsafe.test.ts", "safe.test.ts"],
    );
    let safe = corpora.pop().unwrap();
    let refused = corpora.pop().unwrap();
    assert_eq!(refused.tests.len(), 3);
    assert_eq!(
        refused
            .tests
            .iter()
            .filter(|case| case.exclusion == Some(Exclusion::UnprovedRunner))
            .count(),
        2
    );
    assert!(refused.tests.iter().all(|case| case.exclusion.is_some()));
    assert!(findings_in(refused, "unsafe.test.ts").is_empty());
    assert_eq!(safe.tests.len(), 2);
    assert!(safe.tests.iter().all(|case| case.exclusion.is_none()));
    let findings = findings_in(safe, "safe.test.ts");
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(findings[0].titles, ["safe first", "safe second"]);
}

/// A hook result that never runs cannot turn a hooks-only helper into an unknown test runner.
#[test]
fn unused_hook_results_preserve_the_permanent_duplicate_control() {
    let source =
        include_str!("../../../../fixtures/recall/helper-initializer-equivalent-hooks/run.test.ts");
    for kind in ["const", "let", "var"] {
        let source = source.replace("const stop", &format!("{kind} stop"));
        let corpus = corpora(&[("run.test.ts", &source)], &["run.test.ts"]).remove(0);
        assert_eq!(corpus.tests.len(), 2, "{kind}");
        assert!(
            corpus.tests.iter().all(|case| case.exclusion.is_none()),
            "{kind}"
        );
        let findings = findings_in(corpus, "run.test.ts");
        assert_eq!(findings.len(), 1, "{kind}: {findings:?}");
        assert_eq!(findings[0].rule, Rule::DuplicateTest);
        assert_eq!(findings[0].titles, ["hooked > reads", "plain > reads"]);
    }
}

/// Refusal reaches earlier children in its actual suite, preserving independent root positives.
#[test]
fn an_unproved_suite_call_does_not_clear_its_children_or_taint_the_root() {
    let runner =
        include_str!("../../../../fixtures/recall/framework-runner-named-control/runner.ts");
    let caller="import {test,describe,expect} from 'vitest'; import {defineSlugChecks} from './runner';
      describe('uncertain',()=>{test('early',()=>expect(1).toBe(1));defineSlugChecks(unknown);test('late',()=>expect(1).toBe(1));});
      test('root first',()=>expect(' A '.trim()).toBe('A'));test('root second',()=>expect(' A '.trim()).toBe('A'));";
    let corpus = corpora(
        &[("runner.ts", runner), ("slugs.test.ts", caller)],
        &["slugs.test.ts"],
    )
    .remove(0);
    assert_eq!(corpus.tests.len(), 5);
    assert_eq!(
        corpus
            .tests
            .iter()
            .filter(|case| case.exclusion == Some(Exclusion::UnprovedRunner))
            .count(),
        2
    );
    assert_eq!(
        corpus
            .tests
            .iter()
            .filter(|case| case.exclusion.is_none())
            .count(),
        2
    );
    let findings = findings(corpus);
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(findings[0].titles, ["root first", "root second"]);
}

/// Module metadata does not depend on the invocation, so a runner callback reading
/// `import.meta` is expanded and compared; a callback reading the invocation's own
/// `arguments` stays refused.
#[test]
fn an_import_meta_callback_is_compared_while_arguments_stay_refused() {
    let runner = include_str!("../../../../fixtures/recall/runner-import-meta/runner.ts");
    let caller = include_str!("../../../../fixtures/recall/runner-import-meta/meta.test.ts");
    let corpus = corpora(
        &[("runner.ts", runner), ("meta.test.ts", caller)],
        &["meta.test.ts"],
    )
    .remove(0);
    assert_eq!(corpus.tests.len(), 2);
    assert!(corpus.tests.iter().all(|case| case.exclusion.is_none()));
    let findings = findings(corpus);
    assert_eq!(findings.len(), 2, "{findings:?}");
    assert_eq!(findings[0].rule, Rule::DuplicateTest);
    assert_eq!(
        findings[0].titles,
        ["page reads module metadata", "page reads module metadata"]
    );
    assert_eq!(findings[1].rule, Rule::DuplicateTestName);

    let receiver_runner =
        include_str!("../../../../fixtures/recall/runner-arguments-receiver/runner.ts");
    let receiver_caller =
        include_str!("../../../../fixtures/recall/runner-arguments-receiver/caller.test.ts");
    let corpus = corpora(
        &[
            ("runner.ts", receiver_runner),
            ("caller.test.ts", receiver_caller),
        ],
        &["caller.test.ts"],
    )
    .remove(0);
    assert_eq!(corpus.tests.len(), 1);
    // The refusal surfaces as the wrapper reach: what the callback sees depends on the call.
    assert_eq!(
        corpus.tests[0].exclusion,
        Some(Exclusion::RegisteredElsewhere)
    );
    assert!(findings_in(corpus, "caller.test.ts").is_empty());
}

/// Erased names in the helper leave both imported runner calls comparable.
#[test]
fn erased_type_names_preserve_imported_runner_duplicates() {
    let inputs = [
        (
            "alias.test.ts",
            include_str!("../../../../fixtures/oracle/erased-type-declarations/alias.test.ts"),
            "alias-runner.ts",
            include_str!("../../../../fixtures/oracle/erased-type-declarations/alias-runner.ts"),
            ["alias first", "alias second"],
        ),
        (
            "interface.test.ts",
            include_str!("../../../../fixtures/oracle/erased-type-declarations/interface.test.ts"),
            "interface-runner.ts",
            include_str!(
                "../../../../fixtures/oracle/erased-type-declarations/interface-runner.ts"
            ),
            ["interface first", "interface second"],
        ),
    ];
    for (path, caller, runner_path, runner, titles) in inputs {
        let corpus = corpora(&[(path, caller), (runner_path, runner)], &[path]).remove(0);
        assert_eq!(corpus.tests.len(), 2, "{path}: {corpus:?}");
        assert!(corpus.exclusions().is_empty(), "{path}: {corpus:?}");
        let findings = findings_in(corpus, path);
        assert_eq!(findings.len(), 1, "{path}: {findings:?}");
        assert_eq!(findings[0].rule, Rule::DuplicateTest);
        assert_eq!(findings[0].titles, titles);
    }
}

/// The inline function must be the requested runtime export and have an immutable binding.
#[test]
fn inline_runtime_function_exports_keep_callable_proof() {
    let caller = "import { register } from './runner'; register('first'); register('second');";
    let body = "test(title, () => expect(1).toBe(1));";
    for (declarations, extra, count) in [
        ("", "", 1),
        ("export function register(title: string): void;", "", 1),
        ("export interface unrelated {}", "", 1),
        ("export interface register {}", "register = () => {};", 0),
    ] {
        let runner = format!(
            "import {{ expect, test }} from 'vitest'; {declarations} \
             export function register(title: string) {{ {body} {extra} }}"
        );
        let corpus = corpora(
            &[("caller.test.ts", caller), ("runner.ts", &runner)],
            &["caller.test.ts"],
        )
        .remove(0);
        assert_eq!(corpus.tests.len(), 2, "{runner}: {corpus:?}");
        let findings = findings_in(corpus, "caller.test.ts");
        assert_eq!(findings.len(), count, "{runner}: {findings:?}");
        if let Some(finding) = findings.first() {
            assert_eq!(finding.rule, Rule::DuplicateTest);
            assert_eq!(finding.titles, ["first", "second"]);
        }
    }
}
