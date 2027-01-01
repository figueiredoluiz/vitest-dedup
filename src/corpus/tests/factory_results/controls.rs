//! Regression controls for factory results.
use super::*;

/// Check the assert imported factory data regression control.
pub(super) fn assert_imported_factory_data() {
    let imported_data = corpora(
        &[
            (
                "data.test.ts",
                "import {make} from './factory';const result=make();result.cases.read()",
            ),
            (
                "factory.ts",
                "import {test,expect} from 'vitest';import {data} from './data';export function make(){\
                 const captured=data;return {cases:{read:()=>test('data',()=>expect(captured).toBe(1))}}}",
            ),
            ("data.ts", "export const data=1"),
        ],
        &["data.test.ts"],
    )
    .remove(0);
    assert!(
        imported_data
            .tests
            .iter()
            .any(|case| case.exclusion == Some(Exclusion::RegisteredElsewhere)),
        "{:?}",
        imported_data.tests
    );
}

/// Check the assert uncertain factory transform regression control.
pub(super) fn assert_uncertain_factory_transform() {
    let uncertain_transform = corpora(
        &[
            (
                "uncertain.test.ts",
                "import {make} from './factory';const result=make();result.cases.read(1)",
            ),
            (
                "factory.ts",
                "import {test} from 'vitest';import {only} from './only';export function make(){\
                 const r=flag?only:fn=>fn;return {cases:{read:value=>r(test)('uncertain',()=>value)}}}",
            ),
            ("only.ts", "export function only(fn){return fn.runIf(true)}"),
        ],
        &["uncertain.test.ts"],
    )
    .remove(0);
    assert!(
        uncertain_transform
            .tests
            .iter()
            .any(|case| case.exclusion == Some(Exclusion::RegisteredElsewhere)),
        "{:?}",
        uncertain_transform.tests
    );
}

/// Check the assert unproved factory bindings regression control.
pub(super) fn assert_unproved_factory_bindings(runner: &str) {
    let caller = |binding: &str| {
        format!("import {{make}} from './factory';import {{run}} from './runner';{binding};run();")
    };
    for (factory, binding) in [
        (
            "export function make(){effect();return {cases:{}}}",
            "const cases=make()",
        ),
        (
            "export function make(flag){if(flag)return {cases:{}};return {cases:{}}}",
            "const cases=make(true)",
        ),
        (
            "export function make(){return {...other}}",
            "const cases=make()",
        ),
        (
            "export function make(){return {cases:{run(){}}}}",
            "const cases=make();cases[key]()",
        ),
    ] {
        let source = caller(binding);
        let corpus = corpora(
            &[
                ("a.test.ts", &source),
                ("factory.ts", factory),
                ("runner.ts", runner),
            ],
            &["a.test.ts"],
        )
        .remove(0);
        assert!(
            corpus
                .tests
                .iter()
                .any(|case| case.exclusion == Some(Exclusion::RegisteredElsewhere)),
            "{binding}: {:?}",
            corpus.tests
        );
    }
}
