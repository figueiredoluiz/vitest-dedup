//! Regression controls for namespace syntax.
use super::*;

/// A committed catalog follows the transform's own config discovery: a nearer config that owns the
/// file shadows a failed ancestor, and one that does not keeps the ancestor's failure rules. The
/// working tree keeps its strict check and records no load past any failed ancestor.
#[test]
pub(super) fn single_conditional_namespace_load_follows_the_transform_config_discovery() {
    let root =
        include_str!("../../../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let barrel = include_str!("../../../../fixtures/oracle/conditional-namespace-load/barrel.ts");
    let helper = include_str!("../../../../fixtures/oracle/conditional-namespace-load/helper.ts");
    const BROKEN: &str = r#"{"extends":"./missing.json"}"#;
    const ABSENT_PACKAGE: &str = r#"{"extends":"missing-pkg/tsconfig.json"}"#;
    const OWNS: &str = r#"{"include":["./**"]}"#;
    const EXCLUDES: &str = r#"{"exclude":["**/*"]}"#;
    // Ancestor, nearer config, working-tree loads, committed loads, catalog readable, degraded.
    for (ancestor, nearer, working, committed, readable, degraded) in [
        (BROKEN, "{}", 0, Some(1), true, false),
        (ABSENT_PACKAGE, "{}", 0, Some(1), true, false),
        (BROKEN, OWNS, 0, Some(1), true, false),
        ("{}", "{}", 1, Some(1), true, false),
        ("{}", EXCLUDES, 1, Some(1), true, false),
        ("{}", BROKEN, 0, None, false, false),
        ("{}", ABSENT_PACKAGE, 0, None, true, true),
        (BROKEN, EXCLUDES, 0, None, false, false),
        (ABSENT_PACKAGE, EXCLUDES, 0, None, true, true),
    ] {
        let files = [
            ("src/conditional.test.ts", root),
            ("src/barrel.ts", barrel),
            ("src/helper.ts", helper),
            ("src/tsconfig.json", nearer),
            ("tsconfig.json", ancestor),
        ];
        let label = format!("{ancestor} over {nearer}");
        let [corpus] = corpora(&files, &["src/conditional.test.ts"])
            .try_into()
            .unwrap();
        assert_conditional_namespace_corpus("src/conditional.test.ts", corpus, working);
        assert_committed_config_discovery(&files, &label, (committed, readable, degraded));
    }
}

/// Owned evaluation admissions and refusal controls.
pub(super) const ROOT: &str =
    "import { test } from 'vitest'; import './barrel'; test('root', () => {});";
pub(super) const BARREL: &str = "export * as helper from './helper';";
pub(super) const SELECTED: &str = "if (true) test('helper', () => {});";
pub(super) const EVALUATION_CASES: &[(&str, &str, &str, usize)] = &[
        (ROOT, BARREL, SELECTED, 1),
        (ROOT, BARREL, "import { it as check } from 'vitest'; if (true) check('helper', () => {});", 1),
        (ROOT, BARREL, "if (false) {} else (test('helper', () => {}));", 1),
        (ROOT, BARREL, "declare const erased: boolean; if ((true as boolean)) { test('helper', () => {}); }", 1),
        (ROOT, BARREL, "if (false) test('helper', () => {});", 0),
        (ROOT, BARREL, "if (Date.now()) test('helper', () => {});", 0),
        (ROOT, BARREL, "function later() { if (true) test('helper', () => {}); }", 0),
        (ROOT, BARREL, "if (true) { const test = () => {}; test(); }", 0),
        (ROOT, BARREL, "if (true) test.each([])('helper', () => {});", 0),
        (ROOT, BARREL, "if (true) test(String(1), () => {});", 0),
        (ROOT, BARREL, "if (true) test('helper', () => {}); throw new Error();", 0),
        (ROOT, BARREL, "import './other'; if (true) test('helper', () => {});", 1),
        (ROOT, "export type * as helper from './helper';", SELECTED, 0),
        (ROOT, "import './other'; export * as helper from './helper';", SELECTED, 1),
        (ROOT, "export * from './other'; export * as helper from './helper';", SELECTED, 1),
        (ROOT, "export * as helper from './helper?raw';", SELECTED, 0),
        (ROOT, "export * as helper from './helper' with { type: 'json' };", SELECTED, 0),
        (ROOT, "export * as helper from './helper' with {};", SELECTED, 0),
        (ROOT, "export * as nested from './inner';", SELECTED, 1),
        (ROOT, "export * as helper from './helper'; export {};", SELECTED, 1),
        (ROOT, "export {}; export * as helper from './helper';", SELECTED, 1),
        (ROOT, "export * as helper from './helper';;", SELECTED, 1),
        (
            ROOT,
            include_str!("../../../../fixtures/oracle/conditional-namespace-load/empty-export-barrel.ts"),
            SELECTED,
            1,
        ),
        (ROOT, "export * as helper from './helper'; export {} from './other';", SELECTED, 1),
        (ROOT, "export * as helper from './helper'; export const value = 1;", SELECTED, 1),
        (ROOT, "export * as helper from './helper'; export const value = Date.now();", SELECTED, 0),
        (ROOT, BARREL, "test('helper', () => {});", 1),
        ("import './barrel'; import './other'; import { test } from 'vitest'; test('root', () => {});", BARREL, SELECTED, 1),
        ("import './barrel?raw'; import { test } from 'vitest'; test('root', () => {});", BARREL, SELECTED, 0),
        ("import './barrel' with { type: 'json' }; import { test } from 'vitest'; test('root', () => {});", BARREL, SELECTED, 0),
        ("import { helper } from './barrel'; import { test } from 'vitest'; test('root', () => { void helper });", BARREL, SELECTED, 1),
        ("import './barrel'; import { test, vi } from 'vitest'; vi.mock('./helper', () => ({})); test('root', () => {});", BARREL, SELECTED, 0),
        ("import './helper'; import { test } from 'vitest'; test('root', () => {});", BARREL, SELECTED, 1),
    ];

/// Preserve committed-read eligibility and degradation for each discovery case.
pub(super) fn assert_committed_config_discovery(
    files: &[(&str, &str)],
    label: &str,
    expected: ConfigDiscoveryExpected,
) {
    use crate::lang::Sources;
    let (committed, readable, degraded) = expected;
    let dir = crate::modes::tests::repository_with(
        &files
            .iter()
            .map(|(path, text)| (*path, text.as_bytes()))
            .collect::<Vec<_>>(),
    );
    let project = dir.path().canonicalize().unwrap();
    let view =
        std::sync::Arc::new(crate::modes::RevisionFiles::load(&project, "HEAD", None).unwrap());
    let mut engine = Engine::with_sources(Sources::committed(view.clone()));
    let relative = Path::new("src").join("conditional.test.ts");
    let source = fs::read_to_string(project.join(&relative)).unwrap();
    engine.read(
        &project.join(&relative),
        &relative,
        &source,
        Setting::vitest5(&project),
        false,
        Vec::new(),
    );
    assert_eq!(view.ensure_readable().is_ok(), readable, "{label}");
    assert_eq!(view.configuration_degraded(), degraded, "{label}");
    if let Some(loads) = committed {
        assert_eq!(engine.tests, 2 + loads, "{label}");
        assert_eq!(engine.eligible, 2, "{label}");
    }
}

/// Expected loads, readable source catalog and configuration degradation.
pub(super) type ConfigDiscoveryExpected = (Option<usize>, bool, bool);
