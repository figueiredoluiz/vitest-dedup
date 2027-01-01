//! Corpus regression controls.
use super::*;

/// The engine reads a file into one excluded-file entry: unresolved reasons with counts, parse
/// errors as a partial read, refusals as unparsed, and sites only when asked for.
#[test]
fn the_engine_reports_each_file_once() {
    let dir = tempfile::tempdir().unwrap();
    let setting = Setting::vitest5(dir.path());
    let mut engine = Engine::default();
    let mut read = |name: &str, source: &str, keep_sites| {
        let path = dir.path().join(name);
        fs::write(&path, source).unwrap();
        engine.read(
            &path,
            name.as_ref(),
            source,
            setting,
            keep_sites,
            Vec::new(),
        )
    };
    let (entry, partial) = read("a.test.ts", REPORTED_CASE_SOURCE, true);
    let entry = entry.unwrap();
    assert_eq!(entry.reason, ExclusionReason::NamedCallback);
    assert_eq!((entry.tests_excluded, entry.tests_total), (1, 3));
    assert!(!partial);
    let (entry, partial) = read(
        "b.test.ts",
        "import { test } from 'vitest';\nx = a ?? b || c;\ntest('e', () => {});\n",
        false,
    );
    assert_eq!(entry.unwrap().reason, ExclusionReason::ParseError);
    assert!(partial);
    let (entry, partial) = read("c.test.txt", "test('t', () => {});\n", true);
    assert_eq!(entry.unwrap().reason, ExclusionReason::UnsupportedSource);
    assert!(partial);
    let (entry, partial) = read(
        "d.test.ts",
        "import { test } from 'vitest';\ntest('e', () => {});\n",
        true,
    );
    assert!(entry.is_none());
    assert!(!partial);
    let deep = format!("x = {}1{};\n", "[".repeat(300), "]".repeat(300));
    let (entry, _) = read("f.test.ts", &deep, false);
    assert_eq!(entry.unwrap().reason, ExclusionReason::SourceLimit);
    // An unterminated file is refused, not read in part.
    let (entry, _) = read("e.test.ts", "test('t', () => {\n", false);
    assert_eq!(entry.unwrap().reason, ExclusionReason::ParseError);
    assert_engine_report_population(&engine);
}

/// A file whose every test is unresolved is blind; the files are listed most tests first.
#[test]
fn the_engine_lists_blind_files_most_tests_first() {
    let dir = tempfile::tempdir().unwrap();
    let setting = Setting::vitest5(dir.path());
    let mut engine = Engine::default();
    for (name, count) in [("a.test.ts", 1), ("b.test.ts", 2)] {
        let source = format!(
            "import {{ test, expect }} from 'vitest';\nfunction check() {{ expect(1).toBe(1); }}\n{}",
            "test('named', check);\n".repeat(count)
        );
        let path = dir.path().join(name);
        engine.read(&path, name.as_ref(), &source, setting, false, Vec::new());
    }
    let blind: Vec<_> = engine
        .blind_files()
        .into_iter()
        .map(|file| (file.path.to_str().unwrap().to_owned(), file.tests))
        .collect();
    assert_eq!(
        blind,
        [("b.test.ts".to_owned(), 2), ("a.test.ts".to_owned(), 1)]
    );
}

/// An incomplete trace is listed behind any real cause, and excludes no test from the run.
#[test]
fn an_incomplete_trace_is_listed_last_and_excludes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let setting = Setting::vitest5(dir.path());
    let source = "import { test, expect } from 'vitest';\n\
                  test('t', () => { if (x()) { expect(1).toBe(1); } });\n";
    let path = dir.path().join("a.test.ts");
    let read = |further| {
        let mut engine = Engine::default();
        let (entry, partial) =
            engine.read(&path, "a.test.ts".as_ref(), source, setting, false, further);
        assert!(!partial);
        assert_eq!(engine.unresolved, 0);
        entry.unwrap()
    };
    let alone = read(Vec::new());
    assert_eq!(alone.reason, ExclusionReason::IncompleteTrace);
    assert_eq!(alone.tests_excluded, 0);
    let real = (ExclusionReason::GlobalsUndetermined, "unknown".to_owned());
    let behind = read(vec![real]);
    assert_eq!(behind.reason, ExclusionReason::GlobalsUndetermined);
    assert_eq!(behind.other_reasons, [ExclusionReason::IncompleteTrace]);
}

/// A recovered panic excludes its file and drops the run's caches, which it may have left
/// half-written; a thread that could not start excludes its file and keeps them.
#[test]
fn a_recovered_panic_drops_the_run_caches() {
    let dir = tempfile::tempdir().unwrap();
    let setting = Setting::vitest5(dir.path());
    let fresh = format!("{:?}", Run::default());
    let mut engine = Engine::default();
    fs::write(dir.path().join("b.ts"), "export const b = 1;\n").unwrap();
    let source = "import { test, expect } from 'vitest';\nimport { b } from './b';\ntest('t', () => { expect(b).toBe(1); });\n";
    let path = dir.path().join("a.test.ts");
    engine.read(
        &path,
        "a.test.ts".as_ref(),
        source,
        setting,
        false,
        Vec::new(),
    );
    assert_ne!(format!("{:?}", engine.run), fresh);
    // A thread that never started touched nothing: the caches stay.
    let (entry, partial) = engine.record(RecordRead {
        relative: "s.test.ts".as_ref(),
        read: Err(Failure::Start("refused".to_owned())),
        keep_sites: false,
        further: Vec::new(),
        confined: false,
        limit: None,
    });
    let entry = entry.unwrap();
    assert_eq!(entry.reason, ExclusionReason::ExtractionFailed);
    assert!(entry.detail.contains("could not start"), "{}", entry.detail);
    assert!(partial);
    assert_ne!(format!("{:?}", engine.run), fresh);
    let (entry, partial) = engine.record(RecordRead {
        relative: "p.test.ts".as_ref(),
        read: Err(Failure::Panicked),
        keep_sites: false,
        further: Vec::new(),
        confined: false,
        limit: None,
    });
    assert_eq!(entry.unwrap().reason, ExclusionReason::ExtractionFailed);
    assert!(partial);
    assert_eq!(format!("{:?}", engine.run), fresh);
}

/// A call of a helper that registers only hooks is no excluded case: it registers no test, and
/// its hooks key the tests of its scope. Adding an empty test retains its own excluded participant.
#[test]
fn a_hooks_only_helper_call_is_context_not_an_excluded_test() {
    let server = |extra: &str| {
        format!(
            "import {{ afterEach, beforeEach, test }} from 'vitest'\n\
             export function setupServer() {{ beforeEach(() => {{}}); afterEach(() => {{}}); {extra} }}\n"
        )
    };
    let main = "import { describe, expect, test } from 'vitest'
import { setupServer } from './server'
describe('with', () => {
  setupServer()
  test('t', () => { expect(1).toBe(1) })
})
describe('without', () => {
  test('t', () => { expect(1).toBe(1) })
})
";
    let hooks_only = server("");
    let corpus = corpora(
        &[("server.ts", &hooks_only), ("a.test.ts", main)],
        &["a.test.ts"],
    )
    .remove(0);
    assert_eq!(corpus.tests.len(), 2, "{:?}", corpus.tests);
    assert!(corpus.tests.iter().all(|test| test.exclusion.is_none()));
    assert_ne!(
        corpus.tests[0].key, corpus.tests[1].key,
        "the helper's hooks key its scope"
    );
    assert!(corpus.sites.iter().any(|site| site.kind == "hook-wrapper"));
    let registers = server("test('inside', () => {})");
    let corpus = corpora(
        &[("server.ts", &registers), ("a.test.ts", main)],
        &["a.test.ts"],
    )
    .remove(0);
    assert_eq!(corpus.tests.len(), 3);
    assert_eq!(corpus.exclusions().get(&Exclusion::EmptyBody), Some(&1));
    assert!(!corpus
        .exclusions()
        .contains_key(&Exclusion::RegisteredElsewhere));
}

/// Check the assert engine report population regression control.
fn assert_engine_report_population(engine: &Engine) {
    assert_eq!((engine.tests, engine.unresolved), (5, 1));
    let sites: Vec<_> = engine
        .sites
        .iter()
        .map(|(path, site)| (path.to_str().unwrap(), site.line))
        .collect();
    assert_eq!(
        sites,
        [
            ("a.test.ts", 3),
            ("a.test.ts", 4),
            ("a.test.ts", 5),
            ("d.test.ts", 2)
        ]
    );
    assert!(engine.blind_files().is_empty());
}

/// Named, empty and comparable entries in the same owned file.
const REPORTED_CASE_SOURCE: &str = "import { test, expect } from 'vitest';
function check() { expect(1).toBe(1); }
test('named', check);
test('empty', () => {});
test('kept', () => { expect(1).toBe(1); });
";
