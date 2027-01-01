//! Regression controls for factory results.
use super::*;

/// A static returned-object leaf and an independent proved helper expand in one atomic batch.
#[test]
pub(super) fn an_inert_factory_result_can_coexist_with_a_proved_helper() {
    let runner = include_str!("../../../../fixtures/oracle/factory-result-binding/runner.ts");
    let factory = include_str!("../../../../fixtures/oracle/factory-result-binding/factory.ts");
    for (path, source) in [
        (
            "direct.test.ts",
            include_str!("../../../../fixtures/oracle/factory-result-binding/direct.test.ts"),
        ),
        (
            "destructured.test.ts",
            include_str!("../../../../fixtures/oracle/factory-result-binding/destructured.test.ts"),
        ),
    ] {
        let corpus = corpora(
            &[
                (path, source),
                ("factory.ts", factory),
                ("runner.ts", runner),
            ],
            &[path],
        )
        .remove(0);
        assert_eq!(corpus.tests.len(), 2, "{path}: {:?}", corpus.tests);
        assert!(
            corpus.tests.iter().all(|case| case.exclusion.is_none()),
            "{path}: {:?}",
            corpus.tests
        );
    }

    assert_factory_invocation_order(runner, factory);
    assert_unused_factory_object();
    assert_derived_factory_transform();
    assert_imported_factory_transform();
    assert_imported_factory_data();
    assert_uncertain_factory_transform();
    assert_unproved_factory_bindings(runner);
}

/// Factory and leaf frames both participate in the final comparison outcome.
#[test]
pub(super) fn returned_closure_frames_preserve_equivalence_and_conflicts() {
    let factory = include_str!("../../../../fixtures/oracle/factory-result-binding/factory.ts");
    let callers = [
        (
            "same-a.test.ts",
            "import {make} from './factory';const r=make('same');r.cases.nested.read(1)",
        ),
        (
            "same-b.test.ts",
            "import {make} from './factory';const r=make('same');r.cases.nested.read(1)",
        ),
        (
            "factory-diff.test.ts",
            "import {make} from './factory';const r=make('other');r.cases.nested.read(1)",
        ),
        (
            "leaf-diff.test.ts",
            "import {make} from './factory';const r=make('same');r.cases.nested.read(2)",
        ),
    ];
    let mut files = callers.to_vec();
    files.push(("factory.ts", factory));
    let paths: Vec<_> = callers.iter().map(|(path, _)| *path).collect();
    let corpora = corpora(&files, &paths);
    let keys: Vec<_> = corpora
        .iter()
        .map(|corpus| {
            assert_eq!(corpus.tests.len(), 1, "{:?}", corpus.tests);
            assert!(corpus.tests[0].exclusion.is_none(), "{:?}", corpus.tests);
            corpus.tests[0].key
        })
        .collect();
    assert_eq!(keys[0], keys[1]);
    assert_ne!(keys[0], keys[2]);
    assert_ne!(keys[0], keys[3]);
}

/// Invocation substitution refuses runtime identity and array-hole distinctions JSON erases.
#[test]
pub(super) fn invocation_frames_refuse_erased_reference_semantics() {
    for (name, helper, first, second) in [
        (
            "identity",
            "import {test,expect} from 'vitest';function inner(x,y,title){test(title,()=>expect(x===y).toBe(true))}\
             export function same(a){inner(a,a,'same')}export function distinct(a){inner(a,{},'distinct')}",
            "import {same} from './helper';same({})",
            "import {distinct} from './helper';distinct({})",
        ),
        (
            "holes",
            "import {test,expect} from 'vitest';export function run(a,title){test(title,()=>expect(a[0]).toBe(null))}",
            "import {run} from './helper';run([,],'hole')",
            "import {run} from './helper';run([null],'null')",
        ),
    ] {
        let paths = [format!("{name}-a.test.ts"), format!("{name}-b.test.ts")];
        let files = [
            (paths[0].as_str(), first),
            (paths[1].as_str(), second),
            ("helper.ts", helper),
        ];
        let corpora = corpora(&files, &[paths[0].as_str(), paths[1].as_str()]);
        assert_eq!(
            corpora.iter().map(|corpus| corpus.tests.len()).sum::<usize>(),
            2,
            "{name}: {corpora:?}"
        );
        let outcome = owned_outcome(
            paths
                .iter()
                .zip(corpora)
                .map(|(path, corpus)| (path.as_str(), corpus))
                .collect(),
        );
        assert!(
            outcome
                .findings
                .iter()
                .all(|finding| finding.rule != crate::model::Rule::CrossFileDuplicate),
            "{name}: {:?}",
            outcome.findings
        );
    }
}

/// Check the assert factory invocation order regression control.
pub(super) fn assert_factory_invocation_order(runner: &str, factory: &str) {
    let source = "import {make} from './factory';import {run} from './runner';\
        run();const result=make('shared');result.cases.nested.read(1)";
    let ordered = corpora(
        &[
            ("ordered.test.ts", source),
            ("factory.ts", factory),
            ("runner.ts", runner),
        ],
        &["ordered.test.ts"],
    )
    .remove(0);
    assert_eq!(
        ordered
            .tests
            .iter()
            .map(|case| case.title.as_deref())
            .collect::<Vec<_>>(),
        [Some("inside"), Some("shared 1")],
        "{:?}",
        ordered.tests
    );
}

/// Check the assert unused factory object regression control.
pub(super) fn assert_unused_factory_object() {
    let unused_object = corpora(
        &[
            (
                "unused-object.test.ts",
                "import {make} from './factory';const r=make();r.cases.read()",
            ),
            (
                "factory.ts",
                "import {test,expect} from 'vitest';export function make(){const defaults={timeout:5};\
                 return {cases:{read:()=>test('unused object',()=>expect(1).toBe(1))}}}",
            ),
        ],
        &["unused-object.test.ts"],
    )
    .remove(0);
    assert_eq!(unused_object.tests.len(), 1, "{:?}", unused_object.tests);
    assert_eq!(
        unused_object.tests[0].exclusion, None,
        "{:?}",
        unused_object.tests
    );
}

/// Check the assert derived factory transform regression control.
pub(super) fn assert_derived_factory_transform() {
    let derived_factory = "import {test} from 'vitest';export function make({enabled=true}){\
        const identity=fn=>fn;const conditional=fn=>fn.runIf(enabled);return {cases:{\
        plain:value=>identity(test)('plain',()=>value),\
        conditional:value=>conditional(test)('conditional',()=>value)}}}";
    let derived_caller = "import {make} from './factory';const {cases}=make({});\
        cases.plain(1);cases.conditional(1)";
    let derived = corpora(
        &[
            ("derived.test.ts", derived_caller),
            ("factory.ts", derived_factory),
        ],
        &["derived.test.ts"],
    )
    .remove(0);
    assert_eq!(derived.tests.len(), 2, "{:?}", derived.tests);
    assert!(
        derived.tests.iter().all(|case| case.exclusion.is_none()),
        "{:?}",
        derived.tests
    );
    assert_ne!(derived.tests[0].key, derived.tests[1].key);
}

/// Check the assert imported factory transform regression control.
pub(super) fn assert_imported_factory_transform() {
    let imported_transform = corpora(
        &[
            (
                "imported.test.ts",
                "import {make} from './factory';const result=make();result.cases.read(1)",
            ),
            (
                "factory.ts",
                "import {test} from 'vitest';import {only} from './only';export function make(){\
                 const r=only;return {cases:{read:value=>r(test)('imported',()=>value)}}}",
            ),
            ("only.ts", "export function only(fn){return fn.runIf(true)}"),
        ],
        &["imported.test.ts"],
    )
    .remove(0);
    assert_eq!(
        imported_transform.tests.len(),
        1,
        "{:?}",
        imported_transform.tests
    );
    assert!(
        imported_transform.tests[0].exclusion.is_none(),
        "{:?}",
        imported_transform.tests
    );
}
