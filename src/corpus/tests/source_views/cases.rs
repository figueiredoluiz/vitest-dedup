//! Regression controls for source views.
use super::*;

/// Panic recovery clears cached answers while preserving committed authority and charging it once.
#[test]
pub(super) fn historical_source_authority_survives_cache_recovery() {
    use crate::lang::{SourceTree, Sources};
    use crate::memory::HeapBytes;
    let dir =
        crate::modes::tests::repository_with(&[("helper.ts", b"export function run(){return 1}")]);
    let root = dir.path().canonicalize().unwrap();
    let view = std::sync::Arc::new(crate::modes::RevisionFiles::load(&root, "HEAD", None).unwrap());
    let mut engine = Engine::with_sources(Sources::committed(view.clone()));
    assert_eq!(engine.memory_fields().modules, view.retained_bytes());
    let setting = Setting::vitest5(&root);
    let source="import {test,expect} from 'vitest'; import {run} from './helper'; test('a',()=>expect(run()).toBe(1));";
    let path = root.join("run.test.ts");
    read_historical_fixture(&mut engine, &path, source, setting);

    assert_eq!(engine.tests, 1);
    let first = engine.files[0].1[0].key;
    assert!(engine.files[0].1[0].exclusion.is_none());
    assert_eq!(
        engine.memory_fields().modules,
        engine.run.modules.heap_bytes() + view.retained_bytes()
    );
    std::fs::write(root.join("helper.ts"), "export function run(){return 2}").unwrap();
    engine.record(RecordRead {
        relative: "panic.test.ts".as_ref(),
        read: Err(Failure::Panicked),
        keep_sites: false,
        further: Vec::new(),
        confined: false,
        limit: None,
    });
    read_historical_fixture(&mut engine, &path, source, setting);

    assert_eq!(engine.tests, 2);
    assert_eq!(engine.files[1].1[0].key, first);
    view.ensure_readable().unwrap();
    let mut live = Engine::default();
    read_historical_fixture(&mut live, &path, source, setting);

    assert_eq!(live.tests, 1);
    assert_ne!(live.files[0].1[0].key, first);
}

/// Empty-table diagnostics use the normalizer's recorded row result, never a syntax guess; a suite
/// table proved empty is an empty table, and only another suite declaration is a container.
#[test]
pub(super) fn empty_table_counts_require_proven_zero_rows() {
    for (declaration, empty, cases, containers) in [
        ("test.each([])('empty', n => expect(n).toBe(1));", 1, 0, 0),
        ("test.for([])('empty', n => expect(n).toBe(1));", 1, 0, 0),
        ("test.each([1, 2])('row', n => expect(n).toBe(1));", 0, 2, 0),
        (
            "test.each(unknownRows)('unknown', n => expect(n).toBe(1));",
            0,
            1,
            0,
        ),
        ("describe.each([])('empty %s', () => {});", 1, 0, 0),
        ("describe.each([1])('row %s', () => {});", 0, 0, 1),
        ("describe('plain', () => {});", 0, 0, 1),
    ] {
        let source = format!("import {{describe, test, expect}} from 'vitest'; {declaration}");
        let result = corpora(&[("a.test.ts", &source)], &["a.test.ts"]).remove(0);
        assert_eq!(result.tests.len(), cases, "{declaration}");
        assert_eq!(result.empty_tables, empty, "{declaration}");
        assert_eq!(result.containers, containers, "{declaration}");
    }
}

/// Nothing declared inside a suite table proved to have no rows registers, at any depth; a table
/// with rows, or one whose rows are unread, keeps its tests (counts as Vitest 5.0.5 collects them).
#[test]
pub(super) fn a_suite_table_with_no_rows_registers_nothing_inside_it() {
    let control = "test('control', () => { expect(1).toBe(1); });";
    for (body, cases, containers) in [
        ("describe.each([])('s %s', () => { test('t', () => { expect(1).toBe(1); }); });", 1, 0),
        ("describe.for([])('s %s', () => { test('t', () => { expect(1).toBe(1); }); });", 1, 0),
        (
            "describe('outer', () => { describe.each([])('inner %s', () => { \
             test('t', () => { expect(1).toBe(1); }); }); });",
            1,
            1,
        ),
        (
            "describe.each([])('outer %s', () => { describe('inner', () => { \
             test('deep', () => { expect(1).toBe(1); }); }); });",
            1,
            0,
        ),
        (
            "describe.each(unknownRows)('s %s', () => { test('t', () => { expect(1).toBe(1); }); });",
            2,
            1,
        ),
        ("describe.each([])('s %s', () => { bench('b', () => {}); });", 1, 0),
    ] {
        let source =
            format!("import {{bench, describe, test, expect}} from 'vitest'; {body}\n{control}");
        let result = corpora(&[("a.test.ts", &source)], &["a.test.ts"]).remove(0);
        assert_eq!(result.tests.len(), cases, "{body}");
        assert_eq!(result.containers, containers, "{body}");
    }
}

/// A wrapper called inside a suite table with no rows is never called, so it leaves no
/// `registered-elsewhere` placeholder; with a row, the placeholder stays.
#[test]
pub(super) fn a_wrapper_inside_an_empty_suite_table_leaves_no_placeholder() {
    let runner = "import { test, expect } from 'vitest';\n\
        export function run() { test('first', () => { expect(1).toBe(1); }); }\n";
    for (rows, cases) in [("[]", 1), ("[1]", 2)] {
        let source = format!(
            "import {{describe, test, expect}} from 'vitest'; import {{ run }} from './runner';\n\
             describe.each({rows})('s %s', () => {{ run(); }});\n\
             test('control', () => {{ expect(2).toBe(2); }});"
        );
        let result = corpora(
            &[("a.test.ts", &source), ("runner.ts", runner)],
            &["a.test.ts"],
        )
        .remove(0);
        assert_eq!(result.tests.len(), cases, "{rows}");
        assert_eq!(
            result
                .tests
                .iter()
                .filter(|case| case.exclusion == Some(Exclusion::RegisteredElsewhere))
                .count(),
            cases - 1,
            "{rows}"
        );
    }
}

/// A module no reader can parse, behind a helper two files import, marks both files' reads
/// partial: the helper is read again for each, not answered from its cache.
#[test]
pub(super) fn an_unparsed_module_behind_a_shared_helper_reaches_every_importer() {
    let deep = format!(
        "export const x = {}1{};",
        "(".repeat(40_000),
        ")".repeat(40_000)
    );
    let helper = "import { x } from './deep';\nexport function register() { return x; }\n";
    let caller = "import { register } from './helper';\nregister();\n";
    let result = corpora(
        &[
            ("a.test.ts", caller),
            ("b.test.ts", caller),
            ("helper.ts", helper),
            ("deep.ts", &deep),
        ],
        &["a.test.ts", "b.test.ts"],
    );
    for corpus in &result {
        assert!(
            corpus
                .context_refusals
                .contains(&Exclusion::UnreadableImport),
            "{:?}",
            corpus.context_refusals
        );
    }
}

/// A confinement refusal travels with the module that traverses it: the module's analysis is
/// not cached, so every importer re-derives the refusal and marks its own read partial instead
/// of inheriting silence from a cache hit.
#[test]
pub(super) fn a_confined_module_is_re_analyzed_per_file_so_every_importer_records_the_refusal() {
    let project = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(
        project.path().join("tsconfig.json"),
        format!(
            "{{ \"compilerOptions\": {{ \"paths\": {{ \"~/*\": [\"../{}/*\"] }} }} }}",
            outside.path().file_name().unwrap().to_str().unwrap()
        ),
    )
    .unwrap();
    std::fs::write(
        outside.path().join("helper.ts"),
        "export const check = (v: string) => v;\n",
    )
    .unwrap();
    let module = "import { check } from '~/helper';\nexport const use = (v: string) => check(v);\n";
    let importer = "import { test, expect } from 'vitest';\nimport { use } from './m';\ntest('importer', () => { expect(use('x')).toBe('x'); });\n";
    std::fs::write(project.path().join("m.ts"), module).unwrap();
    std::fs::write(project.path().join("a.test.ts"), importer).unwrap();
    std::fs::write(project.path().join("b.test.ts"), importer).unwrap();

    let mut engine = Engine::default();
    for name in ["a.test.ts", "b.test.ts"] {
        let source = std::fs::read_to_string(project.path().join(name)).unwrap();
        let (entry, partial) = engine.read(
            &project.path().join(name),
            std::path::Path::new(name),
            &source,
            Setting::vitest5(project.path()),
            false,
            Vec::new(),
        );
        let entry = entry.expect(name);
        assert!(
            partial,
            "{name}: the confined import must mark the read partial"
        );
        assert_eq!(entry.reason, ExclusionReason::ImportOutsideRoot, "{name}");
        assert!(
            entry.detail.contains("outside the analysis root"),
            "{entry:?}"
        );
    }
}
