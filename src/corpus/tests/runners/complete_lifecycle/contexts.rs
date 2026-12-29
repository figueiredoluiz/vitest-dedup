//! Effective owners isolate every comparison family without losing positive controls.

use super::*;

/// All comparison contexts consume the same lifecycle dimension.
pub(super) fn keys(test: &TestCase) -> [u64; 6] {
    [
        test.key,
        test.module_key,
        test.similarity_key,
        test.parameterization_key.expect("plain assertion shape"),
        test.subsumption_key.expect("plain assertion events"),
        test.views.as_ref().expect("owned views").context,
    ]
}

/// A generated family varies sibling width and primitive setup values under the same invariant.
#[test]
fn sibling_lifecycles_are_distinct_in_every_context() {
    for width in 2..=8 {
        let mut source = "import { beforeEach, describe, expect, test } from 'vitest';\nimport { install } from './runner';\nlet ready = 0;\n".to_owned();
        for value in 1..=width {
            source.push_str(&format!("describe('scope {value}', () => {{ beforeEach(() => {{ ready = {value} }}); install(); test('caller', () => {{ expect(ready).toBe({value}) }}); }});\n"));
        }
        let corpus = diagnostic(&source, ("runner.ts", RUNNER));
        assert_eq!(corpus.tests.len(), width * 3);
        assert!(corpus.exclusions().is_empty(), "{:?}", corpus.exclusions());
        let helpers: Vec<_> = corpus
            .tests
            .iter()
            .filter(|case| {
                case.title
                    .as_deref()
                    .is_some_and(|title| title.ends_with("helper first"))
            })
            .collect();
        assert_eq!(helpers.len(), width);
        for (index, left) in helpers.iter().enumerate() {
            for right in &helpers[index + 1..] {
                for (left, right) in keys(left).into_iter().zip(keys(right)) {
                    assert_ne!(left, right, "width={width}");
                }
            }
        }
        assert_eq!(duplicate_count("case.test.ts", corpus), width);
    }
}

/// An imported hook in one sibling cannot pollute another sibling's unchanged tests.
#[test]
fn unrelated_suite_retains_its_original_keys() {
    let source = include_str!(
        "../../../../../fixtures/oracle/caller-lifecycle-complete/helper-suite.test.ts"
    );
    assert_eq!(source.matches("installWithHook").count(), 2);
    let plain = source.replace("installWithHook", "install");
    let hooked = diagnostic(source, ("runner.ts", RUNNER));
    let plain = diagnostic(&plain, ("runner.ts", RUNNER));
    assert_eq!((hooked.tests.len(), plain.tests.len()), (5, 5));
    assert!(hooked.exclusions().is_empty());
    assert!(plain.exclusions().is_empty());
    let controls = |corpus: &FileCorpus| {
        corpus
            .tests
            .iter()
            .filter(|case| {
                case.full_title
                    .as_deref()
                    .is_some_and(|title| title.starts_with("unrelated"))
            })
            .map(keys)
            .collect::<Vec<_>>()
    };
    assert_eq!(controls(&hooked).len(), 2);
    assert_eq!(controls(&hooked), controls(&plain));
    assert_eq!(duplicate_count("case.test.ts", hooked), 2);
}

const CROSS_FILE: &[(&str, &str)] = &[
    (
        "first.test.ts",
        include_str!(
            "../../../../../fixtures/oracle/caller-lifecycle-complete/context-first.test.ts"
        ),
    ),
    (
        "second.test.ts",
        include_str!(
            "../../../../../fixtures/oracle/caller-lifecycle-complete/context-second.test.ts"
        ),
    ),
    (
        "phase.test.ts",
        include_str!(
            "../../../../../fixtures/oracle/caller-lifecycle-complete/context-phase.test.ts"
        ),
    ),
    (
        "caller-context-runner.ts",
        include_str!(
            "../../../../../fixtures/oracle/caller-lifecycle-complete/caller-context-runner.ts"
        ),
    ),
];

/// The effect's defining source is identity; an unrelated caller filename is not an effect.
#[test]
fn shared_imported_lifecycle_preserves_cross_file_duplicates() {
    let results = corpora(
        CROSS_FILE,
        &["first.test.ts", "second.test.ts", "phase.test.ts"],
    );
    assert_eq!(results.len(), 3);
    for result in &results {
        assert_eq!(result.tests.len(), 1);
        assert!(result.exclusions().is_empty(), "{:?}", result.exclusions());
    }
    assert_eq!(
        results[0].tests[0].module_key,
        results[1].tests[0].module_key
    );
    assert_ne!(
        results[0].tests[0].module_key,
        results[2].tests[0].module_key
    );
    let outcome = owned_outcome(vec![
        ("first.test.ts", results[0].clone()),
        ("second.test.ts", results[1].clone()),
        ("phase.test.ts", results[2].clone()),
    ]);
    let findings: Vec<_> = outcome
        .findings
        .iter()
        .filter(|finding| finding.rule == Rule::CrossFileDuplicate)
        .collect();
    assert_eq!(findings.len(), 1);
    let paths: Vec<_> = findings[0]
        .locations
        .iter()
        .map(|location| location.path.to_string_lossy().into_owned())
        .collect();
    assert_eq!(paths, ["first.test.ts", "second.test.ts"]);
}
