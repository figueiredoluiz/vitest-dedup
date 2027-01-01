//! Regression controls for eligibility.
use super::*;

/// A title the analyzer cannot resolve cannot safely take part in either name or body comparison.
#[test]
pub(super) fn dynamic_titles_are_excluded_but_literal_titles_remain_comparable() {
    let dynamic = counted_corpus(
        "import { test, expect } from 'vitest';\n\
         const suffix = Math.random();\n\
         test(`first ${suffix}`, () => { expect(1).toBe(1) });\n\
         test(`second ${suffix}`, () => { expect(1).toBe(1) });\n",
        "dynamic.test.ts",
        2,
        2,
    );
    assert!(dynamic
        .tests
        .iter()
        .all(|test| test.exclusion == Some(Exclusion::UnresolvedTitle)));
    assert!(dynamic.context_refusals.is_empty());

    let literal = counted_corpus(
        "import { test, expect } from 'vitest';\n\
         test('first', () => { expect(1).toBe(1) });\n\
         test('second', () => { expect(1).toBe(1) });\n",
        "literal.test.ts",
        2,
        0,
    );
    assert_eq!(literal.tests[0].key, literal.tests[1].key);
}

/// A wrapper call, a module load and a registration function read as a value each register tests
/// this file does not spell: one excluded case each.
#[test]
pub(super) fn what_registers_elsewhere_is_one_excluded_case_per_site() {
    let own = "test('own', () => { expect(1).toBe(1) })\n";
    let elsewhere = format!(
        "import {{ test, expect }} from 'vitest'\nimport {{ suite }} from './suite'\n\
         import './loads'\nsuite()\nrun(test)\n{own}"
    );
    let neighbour = format!(
        "import {{ test, expect }} from 'vitest'\nimport {{ quiet }} from './suite'\n\
         import './quiet'\nquiet()\nrun(1)\n{own}"
    );
    let corpora = corpora(
        &[
            (
                "suite.ts",
                "import { test } from 'vitest'\n\
                 export const suite = () => { test('x', () => {}) }\nexport const quiet = () => 1\n",
            ),
            ("loads.ts", "import { test } from 'vitest'\ntest('on load', () => {})\n"),
            ("quiet.ts", "export const value = 1\n"),
            ("a.test.ts", &elsewhere),
            ("b.test.ts", &neighbour),
        ],
        &["a.test.ts", "b.test.ts"],
    );
    let elsewhere = |corpus: &FileCorpus| {
        corpus
            .exclusions()
            .get(&Exclusion::RegisteredElsewhere)
            .copied()
    };
    assert_eq!(elsewhere(&corpora[0]), Some(3));
    assert_eq!(corpora[0].tests.len(), 4);
    assert_eq!(elsewhere(&corpora[1]), None);
    assert_eq!(corpora[1].tests.len(), 1);
}

/// A proved top-level builder call contributes one load case and retains local comparisons.
#[test]
pub(super) fn inline_exported_builder_records_only_eager_load() {
    let inputs = [
        (
            "load.test.ts",
            include_str!("../../../../fixtures/oracle/stored-builder-producer-load/load.test.ts"),
        ),
        (
            "pure.test.ts",
            include_str!("../../../../fixtures/oracle/stored-builder-producer-load/pure.test.ts"),
        ),
        (
            "eager.ts",
            include_str!("../../../../fixtures/oracle/stored-builder-producer-load/eager.ts"),
        ),
        (
            "deferred.ts",
            include_str!("../../../../fixtures/oracle/stored-builder-producer-load/deferred.ts"),
        ),
    ];
    let mut found = corpora(&inputs, &["load.test.ts", "pure.test.ts"]);
    let load = found.remove(0);
    assert_eq!(load.tests.len(), 3, "{load:?}");
    assert_eq!(
        load.exclusions().get(&Exclusion::RegisteredElsewhere),
        Some(&1)
    );
    assert!(load
        .sites
        .iter()
        .any(|site| site.kind == "module-load" && site.line == 2));
    let findings = owned_findings("load.test.ts", load).findings;
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(findings[0].rule, crate::model::Rule::DuplicateTest);
    assert_eq!(findings[0].titles, ["retained left", "retained right"]);

    let pure = found.remove(0);
    assert_eq!(pure.tests.len(), 1, "{pure:?}");
    assert!(pure.exclusions().is_empty());
    assert!(pure.sites.iter().all(|site| site.kind != "module-load"));
}

/// Every key of a file is the same whichever files the run read before it.
#[test]
pub(super) fn keys_do_not_depend_on_the_order_files_are_read() {
    let test_file = |name: &str| {
        format!(
            "import {{ test, expect, beforeEach }} from 'vitest'\n\
             import {{ helper }} from './m'\nimport {{ x }} from './n'\nimport './setup'\n\
             const local = {}1\nbeforeEach(() => {{ helper() }})\n\
             test('{name}', async () => {{ const n = await import('./n'); expect(x() + local + n.x()).toBe(1) }})\n\
             test.each([[1], [2]])('{name} row', (n) => {{ expect(helper(n)).toBe(n) }})\n",
            "!".repeat(240)
        )
    };
    let (a, b) = (test_file("a"), test_file("b"));
    let files = [
        (
            "m.ts",
            "import { x } from './n'\nexport const helper = (n) => x() + n\n",
        ),
        (
            "n.ts",
            "import { helper } from './m'\nexport const x = () => helper(0)\n",
        ),
        ("setup.ts", "globalThis.ready = true\n"),
        ("a.test.ts", a.as_str()),
        ("b.test.ts", b.as_str()),
    ];
    let runs = runs(
        &files,
        &[&["a.test.ts", "b.test.ts"], &["b.test.ts", "a.test.ts"]],
    );
    let keys = |corpora: &[FileCorpus]| -> Vec<Vec<(Option<usize>, u64, u64)>> {
        corpora
            .iter()
            .map(|corpus| {
                corpus
                    .tests
                    .iter()
                    .map(|test| (test.row, test.key, test.module_key))
                    .collect()
            })
            .collect()
    };
    let forward = keys(&runs[0]);
    let mut backward = keys(&runs[1]);
    backward.reverse();
    assert_eq!(forward[0].len(), 3);
    assert_eq!(forward, backward);
}

/// A hook that builds on the previous value makes what reads it depend on test order; one that
/// sets a value does not.
#[test]
pub(super) fn an_accumulating_hook_makes_its_readers_order_dependent() {
    for (hook, expected) in [
        ("count++", Some(Exclusion::OrderDependentState)),
        ("count += 1", Some(Exclusion::OrderDependentState)),
        ("count = count + 1", Some(Exclusion::OrderDependentState)),
        ("count = 1", None),
        ("other = count + 1", None),
    ] {
        let tests = by_title(&format!(
            "{HEADER}let count = 0\nlet other = 0\n\
             beforeEach(() => {{ {hook} }})\n\
             test('reads', () => {{ expect(count).toBe(1) }})"
        ));
        assert_eq!(tests["reads"].exclusion, expected, "{hook}");
    }
}

/// Every test site is compared or excluded, and each row of a table is a case of its own.
#[test]
pub(super) fn every_test_site_is_compared_or_excluded_and_rows_are_cases() {
    let corpus = corpora(
        &[(
            "a.test.ts",
            "import { test, describe } from 'vitest'\n\
             describe('s', () => {\n\
               test.each([[1], [2], [3]])('row %s', (n) => { expect(n).toBeTruthy() })\n\
               test('plain', () => { expect(1).toBe(1) })\n\
               test('empty', () => {})\n\
               test.each([[1], [2]])('blank %s', () => {})\n\
             })",
        )],
        &["a.test.ts"],
    )
    .remove(0);
    let rows: Vec<_> = corpus.tests.iter().map(|test| test.row).collect();
    // An excluded table is still a case per row.
    assert_eq!(
        rows,
        [Some(0), Some(1), Some(2), None, None, Some(0), Some(1)]
    );
    assert_eq!(corpus.exclusions().get(&Exclusion::EmptyBody), Some(&3));
    let test_sites = corpus
        .sites
        .iter()
        .filter(|site| site.kind == "test")
        .count();
    assert_eq!(test_sites, 4);
    assert_eq!(corpus.sites[0].kind, "describe");
    assert_eq!((corpus.sites[1].line, corpus.sites[1].column), (3, 27));
    assert_eq!(corpus.sites[1].chain, "each.()");
}

/// A row whose every parameter is bound keys like the test that spells its values.
#[test]
pub(super) fn a_bound_row_is_the_test_it_spells() {
    keys(
        "test.each([[1], [2]])('row', (n) => { expect(n).toBe(1) })\n\
         test('spelled', () => { expect(1).toBe(1) })\n\
         test.each([[1]])('unbound', (n, ...rest) => { expect(n).toBe(1) })\n\
         test.each([[1]])('timed row', (n) => { expect(n).toBe(1) }, 1000)\n\
         test('timed spelled', () => { expect(1).toBe(1) }, 1000)",
        &[("row#0", "spelled"), ("timed row#0", "timed spelled")],
        &[("row#1", "spelled"), ("unbound#0", "spelled")],
    );
}
