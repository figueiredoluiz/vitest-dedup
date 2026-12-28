use super::*;

/// A cycle's members read its head before it is known, so a call of what they could not see is
/// not hooks-only, in the head, in a module reading it, or in the test file.
#[test]
fn a_cycle_head_and_its_readers_may_register_tests() {
    let files = [
        (
            "a.ts",
            "import { beforeEach, test } from 'vitest'\nimport { b } from './b'\n\
             export function setup() { beforeEach(() => {}); b() }\n\
             export function cases() { test('hidden', () => {}) }\n\
             export function only() { b() }",
        ),
        (
            "b.ts",
            "import { cases } from './a'\nexport function b() { cases() }",
        ),
        (
            "c.ts",
            "import { beforeEach } from 'vitest'\nimport { setup } from './a'\n\
             export function around() { beforeEach(() => {}); setup() }",
        ),
        (
            "plain.ts",
            "import { beforeEach } from 'vitest'\nexport function hooks() { beforeEach(() => {}) }",
        ),
    ];
    assert_eq!(
        wrapper_calls("import { setup } from './a'\nsetup()", &files),
        ["wrapper@2"]
    );
    assert_eq!(
        wrapper_calls("import { around } from './c'\naround()", &files),
        ["wrapper@2"]
    );
    // A test file's own hooks-only helper calling an export the cycle left out may register tests.
    assert_eq!(
        wrapper_calls(
            "import { beforeEach } from 'vitest'\nimport { only } from './a'\n\
             function setup() { beforeEach(() => {}); only() }\nsetup()",
            &files
        ),
        ["wrapper@4"]
    );
    // A test file reading only complete modules keeps its hooks-only calls.
    assert_eq!(
        wrapper_calls("import { hooks } from './plain'\nhooks()", &files),
        ["hook-wrapper@2"]
    );
}

/// Modules that import each other read the cycle's head before it is known, so a hooks-only
/// answer there may hide a test: what they export may register tests, whichever is read first.
#[test]
fn a_wrapper_in_an_import_cycle_may_register_tests() {
    let files = [
        (
            "a.ts",
            "import { beforeEach } from 'vitest'\nimport { b } from './b'\n\
             export function a(n) { beforeEach(() => {}); if (n) b(n - 1) }",
        ),
        (
            "b.ts",
            "import { test } from 'vitest'\nimport { a } from './a'\n\
             export function b(n) { test('t', () => {}); if (n) a(n - 1) }",
        ),
    ];
    for imports in [
        "import { b } from './b'\nimport { a } from './a'",
        "import { a } from './a'\nimport { b } from './b'",
    ] {
        assert_eq!(
            wrapper_calls(&format!("{imports}\na(1)"), &files),
            ["wrapper@3"],
            "{imports}"
        );
    }
}

/// Past the import depth limit a module reads as registering nothing, so every module whose answer
/// rests on that cut may register tests.
#[test]
fn a_wrapper_past_the_depth_limit_may_register_tests() {
    let modules: Vec<(String, String)> = (0..12)
        .map(|n| {
            let source = if n == 11 {
                format!("import {{ test }} from 'vitest'\nexport function f{n}() {{ test('t', () => {{}}) }}")
            } else {
                format!(
                    "import {{ beforeEach }} from 'vitest'\nimport {{ f{next} }} from './m{next}'\n\
                     export function f{n}() {{ beforeEach(() => {{}}); f{next}() }}",
                    next = n + 1
                )
            };
            (format!("m{n}.ts"), source)
        })
        .collect();
    let files: Vec<(&str, &str)> = modules
        .iter()
        .map(|(path, source)| (path.as_str(), source.as_str()))
        .collect();
    assert_eq!(
        wrapper_calls("import { f0 } from './m0'\nf0()", &files),
        ["wrapper@2"]
    );
}

/// Export caches and active-set reserved capacity are owned even between module reads.
#[test]
fn module_export_cache_retains_owned_bytes() {
    use crate::memory::HeapBytes;
    let mut modules = super::super::Modules::default();
    assert_eq!(modules.heap_bytes(), 0);
    modules.active.reserve(64);
    let reserved = modules.heap_bytes();
    assert!(reserved > 0);
    modules.cache.insert(
        (
            "module.ts".into(),
            (false, crate::framework::Formatting::Unknown),
        ),
        super::super::ModuleExports {
            names: std::sync::Arc::new(
                [("named".repeat(2048), super::super::Export::Namespace)].into(),
            ),
            ..super::super::ModuleExports::default()
        },
    );
    assert!(modules.heap_bytes() > reserved);
}
