//! Regression controls for source views.
use super::*;

/// Diagnostic row views reflect actual owned bodies and leave findings and populations intact.
#[test]
pub(super) fn optional_record_views_preserve_rows_and_charge_their_owned_storage() {
    use crate::memory::HeapBytes;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rows.test.ts");
    let source = "import { test, expect } from 'vitest'; test.each([1, 1, 2])('row', value => expect(value).toBeGreaterThan(0));";
    let setting = record_setting(dir.path());
    let mut ordinary = Engine::default();
    let mut instrumented = Engine::default();
    ordinary.read(
        &path,
        Path::new("rows.test.ts"),
        source,
        setting,
        false,
        vec![],
    );
    instrumented.read(
        &path,
        Path::new("rows.test.ts"),
        source,
        setting,
        true,
        vec![],
    );
    assert_eq!(ordinary.tests, 3);
    assert_eq!(instrumented.tests, 3);
    assert!(instrumented.heap_bytes() > ordinary.heap_bytes());
    assert_optional_record_findings(dir.path(), ordinary, instrumented);
}

/// Known idempotent hook proofs reach records; an unread callback still carries no invented view.
#[test]
pub(super) fn optional_hook_records_read_proved_chains_and_withhold_unread_callbacks() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hooks.test.ts");
    let setting = record_setting(dir.path());
    let mut engine = Engine::default();
    let source = "import { beforeEach, describe, test, expect } from 'vitest'; let cell = 1; beforeEach(() => { cell = 0; }); describe('nested', () => { beforeEach(() => { cell = 0; }); test('reads', () => expect(cell).toBe(0)); });";
    engine.read(
        &path,
        Path::new("hooks.test.ts"),
        source,
        setting,
        true,
        vec![],
    );
    assert_eq!(engine.tests, 1);
    let hooks = engine.take_diagnostic_hooks();
    assert_eq!(hooks.len(), 2);
    assert!(hooks.iter().all(|(_, hook)| hook.effect_key.is_some()));
    assert_eq!(hooks[0].1.effect_key, hooks[1].1.effect_key);
    let mut unknown = Engine::default();
    unknown.read(
        &path,
        Path::new("hooks.test.ts"),
        "import { beforeEach, test } from 'vitest'; beforeEach(missing); test('empty', () => {});",
        setting,
        true,
        vec![],
    );
    assert_eq!(unknown.tests, 1);
    let hooks = unknown.take_diagnostic_hooks();
    assert_eq!(hooks.len(), 1);
    assert!(hooks[0].1.views.is_none());
    assert!(hooks[0].1.effect_key.is_none());
}

/// A suite prefix is read from the inventory's provenance, not the import's spelling: rows under
/// a suite imported through a re-export of the API are compared exactly as a direct import, while
/// rows under a user wrapper keep their scope withheld and no claim is manufactured.
#[test]
pub(super) fn row_claims_follow_the_inventoried_provenance_not_the_import_spelling() {
    let caller = "import { describe, test, expect } from './u'
describe('s', () => {
  test.each([1, 1])('row %i', (n) => { expect(n).toBe(1) })
})
";
    let reexport = "export * from 'vitest'";
    let api_corpus =
        corpora(&[("u.ts", reexport), ("a.test.ts", caller)], &["a.test.ts"]).remove(0);
    assert_eq!(api_corpus.tests.len(), 2);
    assert!(api_corpus.tests.iter().all(|case| case.exclusion.is_none()));
    let outcome = owned_findings("a.test.ts", api_corpus);
    assert_eq!(outcome.findings.len(), 1, "{outcome:?}");
    assert_eq!(
        outcome.findings[0].rule,
        crate::model::Rule::DuplicateEachRow
    );

    let wrapper = "import { describe as d } from 'vitest'
export const describe = (name: string, fn: () => void) => d(name, fn)
export * from 'vitest'
";
    let wrapper_corpus =
        corpora(&[("u.ts", wrapper), ("a.test.ts", caller)], &["a.test.ts"]).remove(0);
    assert_eq!(wrapper_corpus.tests.len(), 3);
    assert!(wrapper_corpus
        .tests
        .iter()
        .all(|case| case.exclusion.is_some()));
    assert!(owned_findings("a.test.ts", wrapper_corpus)
        .findings
        .is_empty());

    // The whole-suite claim reads the same provenance.
    let copies = "import { describe, test, expect } from './u'
describe('same', () => { test('child', () => { expect(1).toBe(1) }) })
describe('same', () => { test('child', () => { expect(1).toBe(1) }) })
";
    let suites = |helper: &str, tests: usize| {
        let corpus = corpora(&[("u.ts", helper), ("a.test.ts", copies)], &["a.test.ts"]).remove(0);
        assert_eq!(corpus.tests.len(), tests);
        owned_findings("a.test.ts", corpus)
            .findings
            .iter()
            .filter(|finding| finding.rule == crate::model::Rule::DuplicateSuite)
            .count()
    };
    assert_eq!(suites(reexport, 2), 1);
    assert_eq!(suites(wrapper, 4), 0);
}

/// An object row's fields are read one property at a time: an unreadable value leaves only its
/// own field unknown, the last of a duplicated key decides, and a spread refuses every field. A
/// whole-row read that spent its budget leaves the per-property read its own.
#[test]
pub(super) fn row_titles_read_object_fields_one_property_at_a_time() {
    let source = format!(
        "{HEADER}const make = () => 1;\n\
         describe('s', () => {{\n\
         test.each([{{ name: 'kept', other: make() }}])('$name', () => {{}});\n\
         test.each([{{ name: 'kept', other: make() }}])('$other', () => {{}});\n\
         test.each([{{ name: 'first', name: make() }}])('$name', () => {{}});\n\
         test.each([{{ name: make(), name: 'last' }}])('$name', () => {{}});\n\
         const base = {{ name: 'base' }};\n\
         test.each([{{ ...base, name: 'spread' }}])('$name', () => {{}});\n\
         test.each([{{ name: 'spent', data: [{literals}], other: make() }}])('$name', () => {{}});\n\
         }});\n",
        literals = vec!["0"; 252].join(", ")
    );
    let corpus = corpora(&[("a.test.ts", &source)], &["a.test.ts"]).remove(0);
    let shown: Vec<Option<String>> = corpus
        .tests
        .into_iter()
        .map(|test| test.full_title)
        .collect();
    let shown: Vec<&str> = shown
        .iter()
        .map(|title| title.as_deref().unwrap_or(""))
        .collect();
    assert_eq!(
        shown,
        [
            "s > kept",
            "s > $other",
            "s > $name",
            "s > last",
            "s > $name",
            "s > spent"
        ]
    );
}

/// Check the assert owned record views regression control.
pub(super) fn assert_owned_record_views(rows: &[TestCase], plain: &[TestCase]) {
    let a = rows[0].views.as_ref().unwrap();
    let b = rows[1].views.as_ref().unwrap();
    let c = rows[2].views.as_ref().unwrap();
    assert_eq!(a.body, b.body);
    assert_ne!(a.body, c.body);
    assert_eq!(a.shape, c.shape);
    assert!(a.shape.is_some());
    assert!(plain.iter().all(|case| case.views.is_none()));
}

/// Read the historical fixture with ordinary reporting settings.
pub(super) fn read_historical_fixture(
    engine: &mut Engine,
    path: &Path,
    source: &str,
    setting: Setting<'_>,
) {
    engine.read(
        path,
        "run.test.ts".as_ref(),
        source,
        setting,
        false,
        Vec::new(),
    );
}

/// Verify optional record findings.
pub(super) fn assert_optional_record_findings(
    root: &Path,
    mut ordinary: Engine,
    mut instrumented: Engine,
) {
    let plain = ordinary.take_files();
    let files = instrumented.take_files();
    assert_eq!(files[0].1.len(), 3);
    assert_owned_record_views(&files[0].1, &plain[0].1);
    let config =
        crate::config::Config::load(root, crate::config::ConfigOverrides::default()).unwrap();
    let off =
        crate::rules::run_with_hooks(&plain, ordinary.suites(), ordinary.hooks(), &config, &[]);
    let on = crate::rules::run_with_hooks(
        &files,
        instrumented.suites(),
        instrumented.hooks(),
        &config,
        &[],
    );
    assert!(on
        .findings
        .iter()
        .any(|finding| finding.rule == crate::model::Rule::DuplicateEachRow));
    assert_eq!(
        serde_json::to_value(off.findings).unwrap(),
        serde_json::to_value(on.findings).unwrap()
    );
}
