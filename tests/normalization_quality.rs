//! Public corpus and rule outcomes retain the syntax dimensions formerly tested in legacy helpers.
use std::path::PathBuf;
use vitest_dedup::config::Config;
use vitest_dedup::corpus::{self, FileCorpus, Run, Setting};
use vitest_dedup::framework::{vitest::DIALECT, Formatting};
use vitest_dedup::model::{Rule, Severity};

/// Three real registrations distinguish an ordinary duplicate from one changed body dimension.
fn read_bodies(shared: &str, changed: &str) -> (tempfile::TempDir, FileCorpus) {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("quality.test.tsx");
    let source = format!(
        "import {{test,expect}} from 'vitest';\n\
         test('ordinary one',()=>{{{shared}}});\n\
         test('ordinary two',()=>{{{shared}}});\n\
         test('changed',()=>{{{changed}}});"
    );
    std::fs::write(&path, &source).unwrap();
    let result = corpus::file(
        &path,
        &source,
        Setting {
            dialect: &DIALECT,
            globals: false,
            root: root.path(),
            benchmarks: false,
            formatting: Formatting::Vitest5,
            compare_suite_rows: true,
        },
        &mut Run::default(),
    )
    .unwrap();
    assert_eq!(result.parse_errors, 0, "{source}");
    assert_eq!(result.tests.len(), 3, "{source}");
    for test in &result.tests {
        assert!(test.exclusion.is_none(), "{source}: {:?}", test.exclusion);
    }
    (root, result)
}

/// A rule-level result prevents a changed dimension from being hidden by either over-merging or refusal.
fn assert_body_dimension(shared: &str, changed: &str) {
    let (root, corpus) = read_bodies(shared, changed);
    let mut config = Config::load(root.path(), Default::default()).unwrap();
    config.rules = Rule::ALL
        .iter()
        .map(|&rule| {
            (
                rule,
                if rule == Rule::DuplicateTest {
                    Severity::Error
                } else {
                    Severity::Off
                },
            )
        })
        .collect();
    config.threshold = 100;
    let outcome = vitest_dedup::rules::run(
        &[(PathBuf::from("quality.test.tsx"), corpus.tests)],
        &config,
    );
    assert!(!outcome.budget_exhausted && !outcome.binding_scan_exhausted);
    assert_eq!(outcome.findings.len(), 1, "{shared} / {changed}");
    assert_eq!(outcome.findings[0].rule, Rule::DuplicateTest);
    assert_eq!(outcome.findings[0].titles, ["ordinary one", "ordinary two"]);
}

/// Constructors, class contents, property polarity and rendered text each decide the final outcome.
#[test]
fn owned_syntax_dimensions_keep_positive_and_conflicting_pairs() {
    for (shared, changed) in [
        ("use(new Date(1));", "use(new Date(2));"),
        (
            "class C { value = 1; } use(new C());",
            "class C { value = 2; } use(new C());",
        ),
        (
            "class C { static { use(1); } } use(C);",
            "class C { static { use(2); } } use(C);",
        ),
        (
            "class C { #a = 1; #b = 2; has(o) { return #a in o; } } use(C);",
            "class C { #a = 1; #b = 2; has(o) { return #b in o; } } use(C);",
        ),
        (
            "const value = 1; use(value);",
            "const value = 2; use(value);",
        ),
        ("render(<p>one</p>);", "render(<p>two</p>);"),
        ("expect(1).not.toBe(2);", "expect(1).toBe(2);"),
    ] {
        assert_body_dimension(shared, changed);
    }
}

/// The last accepted assertion link is recognized whole; its immediate neighbour is not truncated.
#[test]
fn assertion_property_chains_keep_the_exact_sixteen_link_boundary() {
    let body = |links: usize| format!("expect(true){}.ok;", ".to".repeat(links - 1));
    let at = body(16);
    let over = body(17);
    let (_, corpus) = read_bodies(&at, &over);
    // Independently computed leading SHA-256 bytes of `assert:chain:expect` + `.to`*15/16 + `.ok`.
    let at_event = 0xf5b499e7b0563dedffa1a702d74c3258_u128;
    let over_event = 0xea87b2db3c9643550460e08f8957afbd_u128;
    assert_eq!(corpus.tests[0].trace, corpus.tests[1].trace);
    for case in &corpus.tests[..2] {
        assert!(case.trace_complete);
        assert!(
            case.trace.contains(&at_event),
            "accepted assertion chain failed to retain its event: {:?}",
            case.trace
        );
        assert_eq!(case.ordinary_events, 2);
    }
    let over = &corpus.tests[2];
    assert!(!over.trace.contains(&at_event), "no accepted prefix");
    assert!(
        !over.trace.contains(&over_event),
        "no over-limit chain event"
    );
    assert_ne!(corpus.tests[0].trace, over.trace);
}
