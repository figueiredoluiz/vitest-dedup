//! Nested callable capture, export depth and atomic refusal.

use super::*;

/// Equal numeric symbol IDs in different modules never inherit another module's actual values.
#[test]
fn nested_imports_use_their_own_lexical_binding_environment() {
    let leaf = include_str!("../../../../fixtures/recall/runner-nested-binding-isolation/leaf.ts");
    let runner =
        include_str!("../../../../fixtures/recall/runner-nested-binding-isolation/runner.ts");
    let caller =
        include_str!("../../../../fixtures/recall/runner-nested-binding-isolation/run.test.ts");
    let parsed_leaf = crate::lang::parse(std::path::Path::new("leaf.ts"), leaf).unwrap();
    let parsed_runner = crate::lang::parse(std::path::Path::new("runner.ts"), runner).unwrap();
    let crate::lang::Declaration::Function(function) = parsed_runner
        .scopes
        .symbol(parsed_runner.scopes.top_level("run").unwrap())
        .declaration
    else {
        panic!("runner function")
    };
    let parameter = parsed_runner.tree.list(function, "params")[0].unwrap();
    let symbol = parsed_runner
        .scopes
        .symbol_at(parsed_runner.tree.span(parameter).start)
        .unwrap();
    assert_eq!(
        parsed_leaf.scopes.top_level("hidden"),
        Some(symbol),
        "The control must stress numeric symbol reuse across module boundaries"
    );
    let corpus = corpora(
        &[
            ("leaf.ts", leaf),
            ("runner.ts", runner),
            ("run.test.ts", caller),
        ],
        &["run.test.ts"],
    )
    .remove(0);
    assert_eq!(corpus.tests.len(), 3);
    assert!(corpus.tests.iter().all(|case| case.exclusion.is_none()));
    let duplicates: Vec<_> = findings_in(corpus, "run.test.ts")
        .into_iter()
        .filter(|finding| finding.rule == Rule::DuplicateTest)
        .collect();
    assert_eq!(duplicates.len(), 1, "{duplicates:?}");
    assert_eq!(duplicates[0].titles, ["page literal", "page bound"]);
}

/// Nested frames preserve captured and shadowed values, return boundaries and source identities.
#[test]
fn nested_calls_preserve_the_permanent_capture_and_module_initialization_controls() {
    for (files, expected_tests, titles) in [
        (
            vec![
                (
                    "leaf.ts",
                    include_str!(
                        "../../../../fixtures/recall/runner-nested-forwarded-capture/leaf.ts"
                    ),
                ),
                (
                    "runner.ts",
                    include_str!(
                        "../../../../fixtures/recall/runner-nested-forwarded-capture/runner.ts"
                    ),
                ),
                (
                    "run.test.ts",
                    include_str!(
                        "../../../../fixtures/recall/runner-nested-forwarded-capture/run.test.ts"
                    ),
                ),
            ],
            3,
            ["page leaf", "page local"],
        ),
        (
            vec![
                (
                    "runner.ts",
                    include_str!(
                        "../../../../fixtures/recall/runner-nested-module-const/runner.ts"
                    ),
                ),
                (
                    "run.test.ts",
                    include_str!(
                        "../../../../fixtures/recall/runner-nested-module-const/run.test.ts"
                    ),
                ),
            ],
            2,
            ["page first", "page second"],
        ),
    ] {
        assert_capture_outcome(&files, expected_tests, titles);
    }
}

/// Checks the proved duplicate without retaining registrations after a return.
fn assert_capture_outcome(files: &[(&str, &str)], expected_tests: usize, titles: [&str; 2]) {
    let corpus = corpora(files, &["run.test.ts"]).remove(0);
    assert_eq!(corpus.tests.len(), expected_tests);
    assert!(
        corpus.tests.iter().all(|case| case.exclusion.is_none()),
        "{corpus:?}"
    );
    assert!(!corpus
        .tests
        .iter()
        .any(|case| case.title.as_deref() == Some("dead tail")));
    let duplicates: Vec<_> = findings_in(corpus, "run.test.ts")
        .into_iter()
        .filter(|finding| finding.rule == Rule::DuplicateTest)
        .collect();
    assert_eq!(duplicates.len(), 1, "{duplicates:?}");
    assert_eq!(duplicates[0].titles, titles);
}

/// An unproved child discards its parent's speculative registrations and preserves other files.
#[test]
fn nested_refusals_are_atomic_and_do_not_taint_independent_positives() {
    let header = "import {test,expect} from 'vitest';";
    for (runner, leaf) in [
        ("export function run(){test('hidden',()=>{});return run()}", "export const unused=1"),
        ("export function run(){return child()} function child(){test('hidden',()=>{});return run()}", "export const unused=1"),
        ("export function run(){test('hidden',()=>{});return child();const child=()=>test('dead',()=>{})}", "export const unused=1"),
        ("import child from './leaf';export function run(){test('hidden',()=>{});return child(null)}", "import {test} from 'vitest';export default function child({value}){test('child',()=>{})}"),
        ("import {missing} from './leaf';export function run(){test('hidden',()=>{})}", "export function exists(){}"),
        ("import child from './leaf';export function run(){test('hidden',()=>{});return child(unknown)}", "import {test} from 'vitest';export default function child(value){test('child',()=>{})}"),
    ] {
        let runner = format!("{header}{runner}");
        let unsafe_source = "import {test,expect} from 'vitest';import {run} from './runner';test('before',()=>expect(' A '.trim()).toBe('A'));run();test('after',()=>expect(' A '.trim()).toBe('A'));";
        let safe = include_str!("../../../../fixtures/recall/runner-unproved-scope-retention/safe.test.ts");
        let mut results = corpora(&[("runner.ts", &runner), ("leaf.ts", leaf), ("unsafe.test.ts", unsafe_source), ("safe.test.ts", safe)], &["unsafe.test.ts", "safe.test.ts"]);
        let safe = results.pop().unwrap();
        let refused = results.pop().unwrap();
        assert_eq!(refused.tests.len(), 3, "{runner}");
        assert!(refused.tests.iter().all(|case| case.exclusion.is_some() && case.origin.is_none()), "{runner}: {refused:?}");
        assert!(refused.helper_sources.is_empty());
        assert!(findings_in(refused, "unsafe.test.ts").is_empty());
        assert_eq!(safe.tests.len(), 2);
        assert!(safe.tests.iter().all(|case|case.exclusion.is_none()));
        assert_eq!(findings_in(safe, "safe.test.ts").iter().filter(|finding|finding.rule==Rule::DuplicateTest).count(),1);
    }
}

/// Nested calls and re-export resolution consume the same depth allowance.
#[test]
fn nested_export_hops_share_one_depth_budget() {
    for (leaf_hops, expected) in [(4, 3), (5, 1)] {
        let files = depth_project(leaf_hops);
        let refs: Vec<_> = files
            .iter()
            .map(|(name, source)| (name.as_str(), source.as_str()))
            .collect();
        let mut results = corpora(&refs, &["run.test.ts", "warm.test.ts"]);
        let warm = results.pop().unwrap();
        let corpus = results.pop().unwrap();
        assert_eq!(warm.tests.len(), if leaf_hops == 4 { 5 } else { 2 });
        assert!(warm
            .tests
            .iter()
            .all(|case| case.exclusion.is_some() == (leaf_hops == 5)));
        assert_eq!(corpus.tests.len(), expected, "{leaf_hops}");
        if leaf_hops == 4 {
            assert!(corpus.tests.iter().all(|case| case.exclusion.is_none()));
            assert_eq!(
                findings_in(corpus, "run.test.ts")
                    .iter()
                    .filter(|finding| finding.rule == Rule::DuplicateTest)
                    .count(),
                1
            );
        } else {
            assert!(corpus.tests.iter().all(|case| case.exclusion.is_some()));
            assert!(corpus.helper_sources.is_empty());
            assert!(findings_in(corpus, "run.test.ts").is_empty());
        }
    }
}

/// Builds the same cold and prewarmed callers for a configurable leaf re-export depth.
fn depth_project(leaf_hops: usize) -> Vec<(String, String)> {
    let mut files = vec![(
        "run.test.ts".to_owned(),
        "import {run} from './outer0';run();".to_owned(),
    )];
    files.push((
        "warm.test.ts".to_owned(),
        "import {run} from './outer0';import {leaf} from './leaf0';leaf();run();".to_owned(),
    ));
    for i in 0..3 {
        files.push((
            format!("outer{i}.ts"),
            format!("export {{run}} from './outer{}'", i + 1),
        ));
    }
    files.push((
        "outer3.ts".to_owned(),
        "import {test,expect} from 'vitest';import {leaf} from './leaf0';export function run(){test('outer',()=>expect('outer'.includes('out')).toBe(true));return leaf()}".to_owned(),
    ));
    for i in 0..leaf_hops - 1 {
        files.push((
            format!("leaf{i}.ts"),
            format!("export {{leaf}} from './leaf{}'", i + 1),
        ));
    }
    files.push((format!("leaf{}.ts",leaf_hops-1),"import {test,expect} from 'vitest';export function leaf(){test('first',()=>expect(' A '.trim()).toBe('A'));test('second',()=>expect(' A '.trim()).toBe('A'));}".to_owned()));
    files
}
