//! Regression controls for factory transforms.
use super::*;

/// Check the assert captured factory results regression control.
pub(super) fn assert_captured_factory_results() {
    let captured_factory = "import {test,expect} from 'vitest';export function make(mode){\
        function get(){return mode}return {cases:{read:()=>test('case',()=>expect(get()).toBe(1))}}}";
    let paths = ["captured-a.test.ts", "captured-b.test.ts"];
    let files = [
        (
            paths[0],
            "import {make} from './factory';const r=make(1);r.cases.read()",
        ),
        (
            paths[1],
            "import {make} from './factory';const r=make(2);r.cases.read()",
        ),
        ("factory.ts", captured_factory),
    ];
    let captured_results: Vec<_> = runs(&files, &[&[paths[0]], &[paths[1]]])
        .into_iter()
        .map(|mut run| run.remove(0))
        .collect();
    assert_all_wrappers_refused(&captured_results);
    let outcome = owned_outcome(paths.iter().copied().zip(captured_results).collect());
    assert_rule_absent(outcome, crate::model::Rule::CrossFileDuplicate);
}

/// Check the assert nested callable factory regression control.
pub(super) fn assert_nested_callable_factory() {
    let paths = ["captured-a.test.ts", "captured-b.test.ts"];
    let nested_callable_factory = "import {test,expect} from 'vitest';export function make(mode){\
        function get(){return ()=>mode}return {cases:{\
        read:()=>test('case',()=>expect(get()()).toBe(1))}}}";
    let files = [
        (
            paths[0],
            "import {make} from './factory';const r=make(1);r.cases.read()",
        ),
        (
            paths[1],
            "import {make} from './factory';const r=make(2);r.cases.read()",
        ),
        ("factory.ts", nested_callable_factory),
    ];
    let nested_results = corpora(&files, &paths);
    assert_all_wrappers_refused(&nested_results);
    let outcome = owned_outcome(paths.iter().copied().zip(nested_results).collect());
    assert_rule_absent(outcome, crate::model::Rule::CrossFileDuplicate);
}

/// Check the assert sibling factory mutation regression control.
pub(super) fn assert_sibling_factory_mutation() {
    let paths = ["captured-a.test.ts", "captured-b.test.ts"];
    let sibling_factory = "import {test,expect} from 'vitest';let state=0;const id=fn=>fn;\
        export function make(){return {cases:{\
        write:()=>id(test)('write',()=>{state=1}),\
        read:()=>id(test)('read',()=>expect(state).toBe(0))}}}";
    let files = [
        (
            paths[0],
            "import {make} from './factory';const r=make();r.cases.write();r.cases.read()",
        ),
        (
            paths[1],
            "import {make} from './factory';const r=make();r.cases.read()",
        ),
        ("factory.ts", sibling_factory),
    ];
    let sibling_results = corpora(&files, &paths);
    let read_cases: Vec<_> = sibling_results
        .iter()
        .flat_map(|corpus| &corpus.tests)
        .filter(|case| case.title.as_deref() == Some("read"))
        .collect();
    assert_eq!(read_cases.len(), 2, "{sibling_results:?}");
    assert_eq!(
        read_cases[0].exclusion,
        Some(Exclusion::OrderDependentState),
        "{sibling_results:?}"
    );
    assert_eq!(read_cases[1].exclusion, None, "{sibling_results:?}");
    let outcome = owned_outcome(paths.iter().copied().zip(sibling_results).collect());
    assert_rule_absent(outcome, crate::model::Rule::CrossFileDuplicate);
}

/// Check the assert redeclared factory transform regression control.
pub(super) fn assert_redeclared_factory_transform() {
    let redeclared_transform = "import {test} from 'vitest';export function make(){\
        function id(fn){return fn}function id(fn){return fn.fails}\
        return {cases:{read:()=>id(test)('derived',()=>{})}}}";
    let source = "import {test} from 'vitest';import {make} from './factory';\
        const r=make();r.cases.read();test('ordinary',()=>{})";
    let corpus = corpora(
        &[
            ("redeclared-transform.test.ts", source),
            ("factory.ts", redeclared_transform),
        ],
        &["redeclared-transform.test.ts"],
    )
    .remove(0);
    assert!(
        corpus
            .tests
            .iter()
            .any(|case| case.exclusion == Some(Exclusion::RegisteredElsewhere)),
        "{:?}",
        corpus.tests
    );
    let outcome = owned_findings("redeclared-transform.test.ts", corpus);
    assert_rule_absent(outcome, crate::model::Rule::DuplicateTest);
}

/// Check the assert factory initialization regression control.
pub(super) fn assert_factory_initialization() {
    for (body, admitted) in [
        (
            include_str!("../../../../fixtures/oracle/factory-initialization/late-call.test.ts"),
            false,
        ),
        (
            include_str!("../../../../fixtures/oracle/factory-initialization/late-read.test.ts"),
            false,
        ),
        (
            include_str!("../../../../fixtures/oracle/factory-initialization/control.test.ts"),
            true,
        ),
    ] {
        let result = corpora(
            &[
                ("case.test.ts", body),
                (
                    "runner.ts",
                    include_str!("../../../../fixtures/oracle/factory-initialization/runner.ts"),
                ),
            ],
            &["case.test.ts"],
        )
        .remove(0);
        assert!(!result.tests.is_empty());
        assert_eq!(
            result.tests.iter().all(|test| test.exclusion.is_none()),
            admitted,
            "{body}: {:?}",
            result.tests
        );
    }
}
