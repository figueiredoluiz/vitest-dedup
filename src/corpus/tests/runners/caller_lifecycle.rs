//! A completed caller setup proof governs direct and expanded comparisons alike.

use super::*;

const RUNNER: &str = include_str!("../../../../fixtures/oracle/caller-lifecycle-context/runner.ts");
const EACH: &str =
    include_str!("../../../../fixtures/oracle/caller-lifecycle-context/before-each.test.ts");
const ALL: &str =
    include_str!("../../../../fixtures/oracle/caller-lifecycle-context/before-all.test.ts");
const HOOKED: &str = include_str!("../../../../fixtures/oracle/caller-lifecycle-context/hooked.ts");

/// Read one caller from the same owned sources executed by the runtime oracle.
fn caller(source: &str) -> FileCorpus {
    let mut results = corpora(
        &[
            ("runner.ts", RUNNER),
            ("hooked.ts", HOOKED),
            ("case.test.ts", source),
        ],
        &["case.test.ts"],
    );
    assert_eq!(results.len(), 1);
    results.remove(0)
}

/// Every ordinary comparison family retains the lifecycle dimension.
fn keys(test: &TestCase) -> [u64; 5] {
    [
        test.key,
        test.module_key,
        test.similarity_key,
        test.parameterization_key
            .expect("the plain assertion can parameterize"),
        test.subsumption_key
            .expect("the plain assertion has behavior events"),
    ]
}

/// Four equivalent declarations retain all five cases and three spanning duplicate findings.
fn equivalent_routes(source: &str) {
    let corpus = caller(source);
    assert_eq!(corpus.tests.len(), 5);
    assert!(corpus.exclusions().is_empty(), "{:?}", corpus.exclusions());
    let case = |name: &str| {
        corpus
            .tests
            .iter()
            .find(|test| test.title.as_deref() == Some(name))
            .unwrap()
    };
    for name in ["local", "imported", "returned"] {
        let comparable = |test| {
            let [exact, module, similarity, _, subsumption] = keys(test);
            [exact, module, similarity, subsumption]
        };
        assert_eq!(comparable(case(name)), comparable(case("direct")), "{name}");
    }
    // Structural shapes deliberately retain the outside import's declaration site.
    assert_eq!(keys(case("local"))[3], keys(case("direct"))[3]);
    assert_eq!(keys(case("imported"))[3], keys(case("returned"))[3]);
    assert_ne!(keys(case("state")), keys(case("direct")));
    assert_duplicates(corpus, 3, 4);
}

/// Spanning findings must retain the complete expected population of runtime participants.
fn assert_duplicates(corpus: FileCorpus, edges: usize, participants: usize) {
    let outcome = owned_findings("case.test.ts", corpus);
    let groups: Vec<_> = outcome
        .findings
        .iter()
        .filter(|finding| finding.rule == Rule::DuplicateTest)
        .collect();
    assert_eq!(groups.len(), edges);
    assert_eq!(
        groups
            .iter()
            .flat_map(|finding| finding.cases.iter())
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        participants
    );
}

/// Proved per-test setup does not give handwritten tests an extra ambient context.
#[test]
fn before_each_context_is_shared_by_all_routes() {
    equivalent_routes(EACH);
}

/// Once-only fixed writes establish the same stable cells before every callback observes them.
#[test]
fn before_all_context_is_shared_by_all_routes() {
    equivalent_routes(ALL);
}

/// Imported setup preserves lexical observations rather than equating them with literals.
#[test]
fn imported_before_all_keeps_state_identity() {
    let source =
        include_str!("../../../../fixtures/oracle/caller-lifecycle-context/hooked.test.ts");
    let corpus = caller(source);
    assert_eq!(corpus.tests.len(), 3);
    assert!(corpus.exclusions().is_empty());
    let outcome = owned_findings("case.test.ts", corpus);
    let groups: Vec<_> = outcome
        .findings
        .iter()
        .filter(|finding| finding.rule == Rule::DuplicateTest)
        .collect();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].cases.len(), 2);
}

/// Check replacement anchors so a changed seed cannot silently remove a property dimension.
fn replace(source: &str, from: &str, to: &str) -> String {
    assert_eq!(source.matches(from).count(), 1, "{from}");
    source.replace(from, to)
}

/// A completed factory construction contributes registration, not extra ambient effects.
#[test]
fn returned_initializer_preserves_hook_free_comparisons() {
    let source = replace(EACH, "beforeEach(() => { ready = 1 })", "");
    equivalent_routes(&replace(
        &source,
        "expect(ready).toBe(1)",
        "expect(ready).toBe(0)",
    ));
}

/// Vary both setup values and API binding forms without losing any equivalent participant.
#[test]
fn fixed_setup_property_retains_all_routes() {
    for source in [EACH, ALL] {
        for value in ["0", "2", "'ready'"] {
            let source = replace(source, "ready = 1", &format!("ready = {value}"));
            let source = replace(
                &source,
                "expect(ready).toBe(1)",
                &format!("expect(ready).toBe({value})"),
            );
            for aliased in [false, true] {
                let phase = if source.contains("beforeEach") {
                    "beforeEach"
                } else {
                    "beforeAll"
                };
                let source = if aliased {
                    replace(
                        &replace(&source, &format!("{phase},"), &format!("{phase} as setup,")),
                        &format!("{phase}(()"),
                        "setup(()",
                    )
                } else {
                    source.clone()
                };
                equivalent_routes(&source);
            }
        }
    }
}

/// A differing direct body stays comparable and leaves the three helper positives intact.
#[test]
fn changed_direct_body_retains_helper_group() {
    for source in [EACH, ALL] {
        let source = replace(
            source,
            "test('direct', () => { expect(1).toBe(1) })",
            "test('direct', () => { expect(2).toBe(2) })",
        );
        let corpus = caller(&source);
        assert_eq!(corpus.tests.len(), 5);
        assert!(corpus.exclusions().is_empty());
        assert_duplicates(corpus, 2, 3);
    }
}

/// Neither the reset value nor its phase may disappear from any comparison family.
#[test]
fn setup_dimensions_remain_in_every_key() {
    let baseline = caller(EACH);
    for source in [ALL.to_owned(), replace(EACH, "ready = 1", "ready = 2")] {
        let other = caller(&source);
        for corpus in [&baseline, &other] {
            assert_eq!(corpus.tests.len(), 5);
            assert!(corpus.exclusions().is_empty());
        }
        for name in ["direct", "local", "imported", "returned", "state"] {
            let find = |corpus: &FileCorpus| {
                keys(
                    corpus
                        .tests
                        .iter()
                        .find(|test| test.title.as_deref() == Some(name))
                        .unwrap(),
                )
            };
            for (a, b) in find(&baseline).into_iter().zip(find(&other)) {
                assert_ne!(a, b, "{name}");
            }
        }
    }
}

/// Unproved once-only setup still refuses the entire batch rather than publishing a subset.
#[test]
fn uncertain_before_all_keeps_closed_batch_refused() {
    for source in [
        replace(ALL, "beforeAll(()", "beforeAll(async ()"),
        replace(ALL, "ready = 1", "ready += 1"),
        replace(ALL, "ready = 1", "ready = Date.now()"),
        replace(ALL, "let ready = 0", "declare let ready: number"),
        replace(ALL, "test('direct', ()", "test('direct', async ()"),
        replace(
            ALL,
            "const cases = make()",
            "const cases = make(), extra = unknown()",
        ),
        replace(ALL, "cases.run()", "consume(cases)"),
    ] {
        let corpus = caller(&source);
        assert!(!corpus.tests.is_empty());
        assert!(
            corpus.tests.iter().all(|test| test.exclusion.is_some()),
            "{source}"
        );
        assert!(owned_findings("case.test.ts", corpus).findings.is_empty());
    }
}

/// Diagnostics retain the same setup identity as ordinary comparison keys on every route.
#[test]
fn diagnostic_context_is_shared_by_all_routes() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("runner.ts"), RUNNER).unwrap();
    fs::write(dir.path().join("case.test.ts"), ALL).unwrap();
    let mut run = Run {
        diagnostics: true,
        ..Default::default()
    };
    let corpus = file(
        &dir.path().join("case.test.ts"),
        ALL,
        Setting::vitest5(dir.path()),
        &mut run,
    )
    .unwrap();
    assert_eq!(corpus.tests.len(), 5);
    assert!(corpus.exclusions().is_empty());
    let context = |name: &str| {
        corpus
            .tests
            .iter()
            .find(|test| test.title.as_deref() == Some(name))
            .unwrap()
            .views
            .as_ref()
            .expect("diagnostic view retained")
            .context
    };
    for name in ["local", "imported", "returned"] {
        assert_eq!(context(name), context("direct"), "{name}");
    }
}

/// The setup sequence retains phase order even when all writes establish the same fixed cell.
#[test]
fn setup_phase_order_remains_in_context() {
    let source = replace(EACH, "beforeEach,", "beforeAll, beforeEach,");
    let each = "beforeEach(() => { ready = 1 })";
    let all = "beforeAll(() => { ready = 1 })";
    let first = caller(&replace(&source, each, &format!("{all}\n{each}")));
    let second = caller(&replace(&source, each, &format!("{each}\n{all}")));
    for corpus in [&first, &second] {
        assert_eq!(corpus.tests.len(), 5);
        assert!(corpus.exclusions().is_empty());
    }
    for (a, b) in keys(&first.tests[0])
        .into_iter()
        .zip(keys(&second.tests[0]))
    {
        assert_ne!(a, b);
    }
}

/// Imported once-only setup uses the same uncertainty boundary as caller setup.
#[test]
fn imported_setup_still_requires_fixed_synchronous_writes() {
    assert_eq!(HOOKED.matches("beforeAll").count(), 2);
    let source =
        include_str!("../../../../fixtures/oracle/caller-lifecycle-context/hooked.test.ts");
    for helper in [
        replace(HOOKED, "ready = 1", "ready += 1"),
        replace(HOOKED, "beforeAll(()", "beforeAll(async ()"),
        HOOKED.replace("beforeAll", "afterEach"),
    ] {
        let results = corpora(
            &[("hooked.ts", &helper), ("case.test.ts", source)],
            &["case.test.ts"],
        );
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].tests.len(), 2);
        assert!(results[0].tests.iter().all(|test| test.exclusion.is_some()));
    }
}
