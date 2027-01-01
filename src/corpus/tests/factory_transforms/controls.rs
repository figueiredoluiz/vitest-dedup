//! Regression controls for factory transforms.
use super::*;

/// Direct helpers retain harmless arity differences while refusing replaced parameter bindings.
#[test]
pub(super) fn runner_arity_and_parameter_redeclaration_keep_javascript_semantics() {
    let helper = "import {test,expect} from 'vitest';export function run(unused){test('constant',()=>expect(1).toBe(1))}";
    let paths = ["missing.test.ts", "extra.test.ts"];
    let files = [
        (paths[0], "import {run} from './helper';run()"),
        (paths[1], "import {run} from './helper';run(1,2)"),
        ("helper.ts", helper),
    ];
    let arity_results = corpora(&files, &paths);
    assert!(
        arity_results
            .iter()
            .flat_map(|corpus| &corpus.tests)
            .all(|case| case.exclusion.is_none()),
        "{arity_results:?}"
    );
    let outcome = owned_outcome(paths.iter().copied().zip(arity_results).collect());
    assert_eq!(
        outcome
            .findings
            .iter()
            .filter(|finding| finding.rule == crate::model::Rule::CrossFileDuplicate)
            .count(),
        1,
        "{:?}",
        outcome.findings
    );

    let redeclared = "import {test,expect} from 'vitest';export function run(a){function a(){};\
        test('redeclared',()=>expect(a).toBe(1))}";
    let ordinary = "import {test,expect} from 'vitest';export function run(a){\
        test('ordinary',()=>expect(a).toBe(1))}";
    let paths = ["redeclared.test.ts", "ordinary.test.ts"];
    let files = [
        (paths[0], "import {run} from './redeclared';run(1)"),
        (paths[1], "import {run} from './ordinary';run(1)"),
        ("redeclared.ts", redeclared),
        ("ordinary.ts", ordinary),
    ];
    let redeclared_results = corpora(&files, &paths);
    assert_eq!(
        redeclared_results
            .iter()
            .map(|corpus| corpus.tests.len())
            .sum::<usize>(),
        2,
        "{redeclared_results:?}"
    );
    let outcome = owned_outcome(paths.iter().copied().zip(redeclared_results).collect());
    assert_rule_absent(outcome, crate::model::Rule::CrossFileDuplicate);
}

/// Check the assert inherited factory defaults regression control.
pub(super) fn assert_inherited_factory_defaults() {
    let inherited_factory =
        "import {test,expect} from 'vitest';export function make({constructor=1}){\
        return {cases:{read:()=>test('case',()=>expect(constructor).toBe(1))}}}";
    let paths = ["inherited.test.ts", "own.test.ts"];
    let files = [
        (
            paths[0],
            "import {make} from './factory';const r=make({});r.cases.read()",
        ),
        (
            paths[1],
            "import {make} from './factory';const r=make({constructor:1});r.cases.read()",
        ),
        ("factory.ts", inherited_factory),
    ];
    let results: Vec<_> = runs(&files, &[&[paths[0]], &[paths[1]]])
        .into_iter()
        .map(|mut run| run.remove(0))
        .collect();
    assert!(
        results[0]
            .tests
            .iter()
            .all(|case| case.exclusion == Some(Exclusion::RegisteredElsewhere)),
        "{:?}",
        results[0].tests
    );
    assert_eq!(results[1].tests.len(), 1, "{:?}", results[1].tests);
    assert!(
        results[1].tests[0].exclusion.is_none(),
        "{:?}",
        results[1].tests
    );
    let outcome = owned_outcome(paths.iter().copied().zip(results).collect());
    assert_rule_absent(outcome, crate::model::Rule::CrossFileDuplicate);
}

/// Check the assert nested factory defaults regression control.
pub(super) fn assert_nested_factory_defaults() {
    let nested_factory =
        "import {test,expect} from 'vitest';export function make({ignored:{},value}){\
        return {cases:{read:()=>test('case',()=>expect(value).toBe(1))}}}";
    let paths = ["missing-nested.test.ts", "present-nested.test.ts"];
    let files = [
        (
            paths[0],
            "import {make} from './factory';const r=make({value:1});r.cases.read()",
        ),
        (
            paths[1],
            "import {make} from './factory';const r=make({ignored:{},value:1});r.cases.read()",
        ),
        ("factory.ts", nested_factory),
    ];
    let nested_results: Vec<_> = runs(&files, &[&[paths[0]], &[paths[1]]])
        .into_iter()
        .map(|mut run| run.remove(0))
        .collect();
    assert_all_wrappers_refused(&nested_results);
    let outcome = owned_outcome(paths.iter().copied().zip(nested_results).collect());
    assert_rule_absent(outcome, crate::model::Rule::CrossFileDuplicate);
}

/// Check the assert async factory transforms regression control.
pub(super) fn assert_async_factory_transforms() {
    for transform in ["async fn=>fn", "function*(fn){return fn}"] {
        let factory = format!(
            "import {{test}} from 'vitest';export function make(){{const identity={transform};\
             return {{cases:{{read:()=>identity(test)('case',()=>{{}})}}}}}}"
        );
        let corpus = factory_corpus(
            &factory,
            "import {make} from './factory';const r=make();r.cases.read()",
        );
        assert!(
            corpus
                .tests
                .iter()
                .any(|case| case.exclusion == Some(Exclusion::RegisteredElsewhere)),
            "{transform}: {:?}",
            corpus.tests
        );
    }
}

/// Check the assert unproved factory default calls regression control.
pub(super) fn assert_unproved_factory_default_calls() {
    for (factory, call) in [
        (
            "import {test} from 'vitest';export function make(unused=test('hidden',()=>{})){\
             return {cases:{read:()=>test('case',()=>{})}}}",
            "make()",
        ),
        (
            "import {test} from 'vitest';export function make({unused=boom()}){\
             return {cases:{read:()=>test('case',()=>{})}}}",
            "make({})",
        ),
    ] {
        let caller = format!("import {{make}} from './factory';const r={call};r.cases.read()");
        let corpus = corpora(
            &[("case.test.ts", &caller), ("factory.ts", factory)],
            &["case.test.ts"],
        )
        .remove(0);
        assert!(
            corpus
                .tests
                .iter()
                .any(|case| case.exclusion == Some(Exclusion::RegisteredElsewhere)),
            "{factory}: {:?}",
            corpus.tests
        );
    }
}

/// Check the assert effectful factory conditions regression control.
pub(super) fn assert_effectful_factory_conditions() {
    for condition in ["test('hidden',()=>{})", "boom()"] {
        let factory = format!(
            "import {{test}} from 'vitest';export function make(){{\
             const conditional=fn=>fn.runIf({condition});\
             return {{cases:{{read:()=>conditional(test)('case',()=>{{}})}}}}}}"
        );
        let corpus = factory_corpus(
            &factory,
            "import {make} from './factory';const r=make();r.cases.read()",
        );
        assert!(
            corpus
                .tests
                .iter()
                .any(|case| case.exclusion == Some(Exclusion::RegisteredElsewhere)),
            "{condition}: {:?}",
            corpus.tests
        );
    }
}

/// Check the assert mutable factory parameters regression control.
pub(super) fn assert_mutable_factory_parameters() {
    let mutable_factory = "import {test,expect} from 'vitest';export function make(){\
        const id=fn=>fn;return {cases:{\
        left:(x,y)=>id(test)('left',()=>{x=2;expect(y).toBe(1)}),\
        right:(x,y)=>id(test)('right',()=>{y=2;expect(y).toBe(1)})}}}";
    let mutable = corpora(
        &[
            (
                "mutable.test.ts",
                "import {make} from './factory';const r=make();r.cases.left(1,1);r.cases.right(1,1)",
            ),
            ("factory.ts", mutable_factory),
        ],
        &["mutable.test.ts"],
    )
    .remove(0);
    assert_eq!(mutable.tests.len(), 3, "{:?}", mutable.tests);
    assert!(
        mutable
            .tests
            .iter()
            .all(|case| case.exclusion == Some(Exclusion::RegisteredElsewhere)),
        "{:?}",
        mutable.tests
    );
    let outcome = owned_findings("mutable.test.ts", mutable);
    assert_rule_absent(outcome, crate::model::Rule::DuplicateTest);
}
