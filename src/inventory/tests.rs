use super::{
    inventory, Input, Inventory, Label, Modules, Provenance, Reach, Setting, Site, SiteKind,
};
use crate::framework::vitest::DIALECT;
use crate::framework::{HookTiming, Registers};
use crate::lang::{parse, Lines};
use std::fs;
use std::path::Path;

mod array_slots;
mod export_identity;
mod import_limits;
mod imported_sequence;
mod object_fields;
mod reach_scaling;
mod records;
mod sequence_values;
mod stored_sequence;

/// The inventory of `main` (`a.test.ts`) in a project holding `files` besides it.
fn inventory_of(main: &str, files: &[(&str, &str)], globals: bool) -> (Inventory, String) {
    let (found, _) = inventory_with_tree(main, files, globals);
    (found, main.to_owned())
}

/// The inventory and the exact parsed tree its node identities belong to.
fn inventory_with_tree(
    main: &str,
    files: &[(&str, &str)],
    globals: bool,
) -> (Inventory, crate::lang::Parsed) {
    let dir = tempfile::tempdir().unwrap();
    for (path, content) in files {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }
    let path = dir.path().join("a.test.ts");
    fs::write(&path, main).unwrap();
    let parsed = parse(&path, main).unwrap();
    let setting = Setting {
        dialect: &DIALECT,
        globals,
        root: dir.path(),
        major: crate::framework::Formatting::Unknown,
    };
    let found = inventory(
        Input::new(&path, main, &parsed, setting),
        &mut Modules::default(),
    );
    (found, parsed)
}

/// Inspect a fixture call while retaining an independent direct registration.
fn fixture_call_sites(imports: &str, expression: &str) -> Vec<Site> {
    let source = format!(
        "{imports} import {{test as control}} from 'vitest'; {expression}; control('retained', () => {{}});"
    );
    sites_with_retained_control(&source, &[], false)
}

/// A registration route must keep its independent direct control.
fn sites_with_retained_control(source: &str, files: &[(&str, &str)], globals: bool) -> Vec<Site> {
    let (found, parsed) = inventory_with_tree(source, files, globals);
    assert_eq!(parsed.parse_errors, 0, "{source}");
    assert!(
        found.sites.iter().any(|site| {
            site.title.as_deref() == Some("retained")
                && site.kind == SiteKind::Registers(Registers::Test)
        }),
        "{source}: {found:?}"
    );
    found.sites
}

/// Each site as `kind@line:column chain provenance`.
fn sites(main: &str, files: &[(&str, &str)], globals: bool) -> Vec<String> {
    let (found, source) = inventory_of(main, files, globals);
    let lines = Lines::new(&source);
    found
        .sites
        .iter()
        .map(|site| {
            let kind = match site.kind {
                SiteKind::Registers(Registers::Test) => "test".to_owned(),
                SiteKind::Registers(Registers::Suite) => "suite".to_owned(),
                SiteKind::Registers(Registers::Bench) => "bench".to_owned(),
                SiteKind::Registers(Registers::Hook(timing)) => format!("{timing:?}"),
                SiteKind::Wrapper(Reach::Tasks) => "wrapper".to_owned(),
                SiteKind::Wrapper(Reach::Hooks | Reach::Hook) => "hook-wrapper".to_owned(),
            };
            let (line, column) = lines.position(&source, site.position);
            let provenance = match site.provenance {
                Provenance::Direct => "",
                Provenance::Global => " global",
                Provenance::Wrapper | Provenance::Derived => " via-wrapper",
            };
            format!(
                "{kind}@{line}:{column} {}{provenance}",
                site.chain.join(".")
            )
        })
        .collect()
}

#[test]
fn every_way_to_reach_the_api_is_a_site() {
    let found = sites(
        "import { test, describe, beforeEach, bench } from 'vitest'\n\
         import * as v from 'vitest'\n\
         const { it } = import.meta.vitest\n\
         const t = test\n\
         const my = test.extend({ a: 1 })\n\
         describe('s', () => {\n\
           beforeEach(() => {})\n\
           v.it('a', () => {})\n\
           it('b', () => {})\n\
           t.skip('c', () => {})\n\
           my('d', () => {})\n\
           test.each([[1], [2]])('e %s', (n) => {})\n\
           bench('f', () => {})\n\
         })",
        &[],
        false,
    );
    assert_eq!(
        found,
        [
            "suite@6:1 ",
            "BeforeEach@7:1 ",
            "test@8:3 it",
            "test@9:1 ",
            "test@10:3 skip",
            // No `my` site: destructuring `import.meta.vitest` reads the receiver untracked, so
            // each read of the stored builder is an escape instead.
            "test@12:22 each.()",
            "bench@13:1 ",
        ]
    );
}

/// A conditional callee is a site, but it reads the receiver untracked, so a stored fixture
/// builder in the same file is no longer a registration value: its call is not a site.
#[test]
fn an_untracked_receiver_read_drops_the_stored_builder_site() {
    let source = |callee: &str| {
        format!(
            "import {{ test }} from 'vitest'\n\
             const my = test.extend({{ a: 1 }})\n\
             my('d', () => {{}})\n\
             {callee}('g', () => {{}})"
        )
    };
    assert_eq!(
        sites(&source("test.only"), &[], false),
        ["test@3:1 ", "test@4:6 only"]
    );
    assert_eq!(
        sites(&source(";(only ? test.only : test)"), &[], false),
        ["test@4:3 "]
    );
}

#[test]
fn a_free_name_is_the_api_only_under_globals() {
    let main = "describe('s', () => { it('a', () => {}); afterAll(() => {}) })";
    assert!(sites(main, &[], false).is_empty());
    assert_eq!(
        sites(main, &[], true),
        [
            "suite@1:1  global",
            "test@1:23  global",
            "AfterAll@1:42  global"
        ]
    );
    // A declared name shadows the global.
    assert!(sites("const it = (a, b) => {}\nit('a', () => {})", &[], true).is_empty());
}

/// Nothing inside a test, row or hook callback is a site: Vitest collects the file before those
/// callbacks run and refuses or ignores a registration made while they do. A suite callback runs
/// at collection, so what it holds stays a site.
#[test]
fn registrations_inside_runtime_callbacks_are_not_sites() {
    let helper = (
        "u.ts",
        "import { beforeAll } from 'vitest'\n\
         export function setup() { beforeAll(() => {}); return { value: () => 1 } }",
    );
    let found = |main: &str| sites(main, &[helper], false);
    let header = "import { describe, test, beforeAll, beforeEach, afterEach } from 'vitest'\n\
                  import { setup } from './u'\n";
    for body in [
        "test('t', () => { test('x', () => {}); beforeEach(() => {}); setup().value() })",
        "beforeAll(() => { test('x', () => {}) })",
        "beforeEach(() => { afterEach(() => {}) })",
        "test.each([1])('r %i', () => { test('x', () => {}) })",
    ] {
        assert_eq!(found(&format!("{header}{body}")).len(), 1, "{body}");
    }
    let suite = found(&format!(
        "{header}describe('s', () => {{ const {{ value }} = setup(); value(); test('a', () => {{}}) }})"
    ));
    assert_eq!(suite.len(), 4, "{suite:?}");

    // A local function runs only at runtime when every call of it does; then its calls are not
    // sites either. Calling it in the suite body, keeping it as a value, reassigning or exporting
    // it, or never calling it keeps its sites.
    let locals = |declare: &str, use_it: &str| {
        found(&format!(
            "{header}describe('s', () => {{ const {{ value }} = setup(); {declare}; {use_it} \
             test('a', () => {{ check() }}) }})"
        ))
        .len()
    };
    let check = "function check() { return value() }";
    assert_eq!(locals(check, ""), 3);
    assert_eq!(locals("const check = () => value()", ""), 3);
    assert_eq!(
        locals(
            "function inner() { return value() }; function check() { return inner() }",
            ""
        ),
        3
    );
    assert_eq!(locals(check, "check();"), 5);
    assert_eq!(locals(check, "const kept = [check];"), 4);
    assert_eq!(locals("let check = () => value(); check = () => 1", ""), 4);
    // A direct `eval` may read or rebind the local without a recorded reference.
    assert_eq!(locals(check, "eval('');"), 4);
    // A removal propagates down a chain: one call from the suite body keeps every link's sites.
    let chain = "function inner() { return value() }; function mid() { return inner() }; \
                 function check() { return mid() }";
    assert_eq!(locals(chain, ""), 3);
    assert!(locals(chain, "check();") > 3);

    // A recursive reference is not an external call. If nobody calls the function, its sites
    // remain visible as the proof of what calling it could register.
    let recursive = found(&format!(
        "{header}describe('s', () => {{ const {{ value }} = setup(); \
         function unused() {{ unused(); return value() }}; test('a', () => {{}}) }})"
    ));
    assert_eq!(recursive.len(), 5, "{recursive:?}");
}

/// Removing a collection-time caller must flow through its callees without rescanning every
/// candidate. The former fixpoint loop took quadratic time for this callee-first chain.
#[test]
fn collection_time_helper_chains_are_bounded() {
    let mut main = String::from(
        "import { test } from 'vitest'\n\
         function f0() { return 1 }\n",
    );
    for level in 1..2_000 {
        main.push_str(&format!(
            "function f{level}() {{ return f{}() }}\n",
            level - 1
        ));
    }
    main.push_str(
        "f1999();\n\
         test('a', () => {});\n\
         test('b', () => {});\n",
    );
    let started = std::time::Instant::now();
    assert_eq!(sites(&main, &[], false).len(), 2);
    assert!(started.elapsed() < std::time::Duration::from_secs(2));
}

/// A test function carries the suite and hook registrations as members (`test.describe`,
/// `test.beforeEach`): each is the top-level function, so nothing chained before it applies. A
/// call before the member ran code the registration does not record, so that site is a wrapper;
/// a table's call returns a function that carries none.
#[test]
fn a_test_function_member_registers_what_the_top_level_name_does() {
    let main = "import { test, it } from 'vitest'\n\
         test.beforeEach(() => {})\n\
         it.skip.afterAll(() => {})\n\
         test.extend({ a: 1 }).aroundEach(async (run) => { await run() })\n\
         test.only.describe.skip('s', () => {})\n\
         test.skipIf(true).suite('t', () => {})\n\
         const group = test.describe\n\
         group('u', () => {})\n\
         test.each([[1]]).describe('v', () => {})\n\
         test.skip('w', () => {})\n\
         ;(globalThis.flag ? test : it).describe('x', () => {})";
    assert_eq!(
        sites(main, &[], false),
        [
            "BeforeEach@2:6 ",
            "AfterAll@3:9 ",
            "wrapper@4:23 extend.().aroundEach via-wrapper",
            "suite@5:20 skip",
            "wrapper@6:19 skipIf.().suite via-wrapper",
            "suite@8:1 ",
            "test@9:18 each.().describe",
            "test@10:6 skip",
            "wrapper@11:32 describe via-wrapper",
        ]
    );
    let (found, _) = inventory_of(main, &[], false);
    let members: Vec<bool> = found
        .sites
        .iter()
        .map(|site| site.member.is_some())
        .collect();
    assert_eq!(
        members,
        [true, true, false, true, false, false, false, false, false]
    );
}

/// Vitest calls a suite factory with its `test` API, so a call through a suite callback's parameter
/// is a wrapper call; a table's callback receives a row, so its parameters are ordinary values.
#[test]
fn a_suite_callback_parameter_is_a_wrapper() {
    let wrappers = |main: &str| {
        sites(main, &[], false)
            .iter()
            .filter(|site| site.starts_with("wrapper@"))
            .count()
    };
    for (main, expected) in [
        (
            "import { describe } from 'vitest'\n\
             describe('s', (test) => { test('a', () => {}); test.skip('b', () => {}) })",
            2,
        ),
        (
            "import { describe } from 'vitest'\n\
             describe('s', { timeout: 1 }, function ({ skip }) { skip('a', () => {}) })",
            1,
        ),
        (
            "import { describe } from 'vitest'\n\
             describe.concurrent('s', (t) => { const u = t; u('a', () => {}) })",
            1,
        ),
        (
            "import { describe, test } from 'vitest'\n\
             describe('s', (api) => { test('a', () => {}) })",
            0,
        ),
        (
            "import { describe } from 'vitest'\n\
             describe.each([[() => 1]])('s %s', (make) => { make() })",
            0,
        ),
        (
            "import { describe } from 'vitest'\n\
             describe.for([[() => 1]])('s %s', ([make]) => { make() })",
            0,
        ),
    ] {
        assert_eq!(wrappers(main), expected, "{main}");
    }
}

/// Names that only look like the API (a member `foo.test`, an `it` from another package) and
/// builder or table calls that are never invoked register nothing.
#[test]
fn lookalikes_and_fixture_builders_register_nothing() {
    let found = sites(
        "import { test } from 'vitest'\n\
         import { it } from 'other'\n\
         foo.test('a', () => {})\n\
         it('b', () => {})\n\
         test.extend({ a: 1 })\n\
         test.scoped({ a: 2 })\n\
         test.each([[1]])\n\
         vi.fn()",
        &[],
        false,
    );
    assert!(found.is_empty(), "{found:?}");
}

/// Non-hoisted mocks alter dynamic imports when they run, so their file needs a context refusal.
#[test]
fn non_hoisted_mocks_are_found_only_through_stable_vitest_bindings() {
    let refused = [
        "import { vi } from 'vitest'; vi.doMock('./dep', () => ({}));",
        "import { vi as mocker } from 'vitest'; mocker.doUnmock('./dep');",
        "import { vi } from 'vitest'; vi['doMock']('./dep', () => ({}));",
        "import { vi } from 'vitest'; const mocker = vi; mocker.doMock('./dep');",
        "import * as vitest from 'vitest'; vitest.vi.doMock('./dep');",
        "import * as vitest from 'vitest'; vitest['vi'].doMock('./dep');",
        // A mock Vitest does not hoist, outside a top-level statement.
        "import { test } from 'vitest'; import { vi as tools } from 'vitest'; test('a', () => { tools.mock('./dep') });",
        "import { test, vi } from 'vitest'; test('a', () => { vi['mock']('./dep') });",
        "import { vi as tools } from 'vitest'; const mocked = tools.mock('./dep');",
        // A hoisted call outside the top level: Vitest refuses the file, reachable or not.
        "import { test, vi } from 'vitest'; test('a', () => { vi.mock('./dep') });",
        "import { describe, vi } from 'vitest'; describe('s', () => { vi.unmock('./dep') });",
        "import { vi } from 'vitest'; if (globalThis.flag) vi.mock('./dep');",
        "import { vi } from 'vitest'; function never() { return; vi.mock('./dep') }",
        "import { vi } from 'vitest'; const mocked = vi.mock('./dep');",
        "import { vi } from 'vitest'; if (import.meta.vitest) vi.mock('./dep');",
        "import { vi } from 'vitest'; if (globalThis.vitest) { vi.mock('./dep') }",
        // A guard does not lift a call out of another call Vitest hoists.
        "import { vi } from 'vitest'; vi.mock('./dep', () => { if (import.meta.vitest) { vi.mock('./x') } return {} });",
        "import { vi } from 'vitest'; vi.unmock((() => { if (import.meta.vitest) { vi.mock('./x') } return './dep' })());",
        "import { vi } from 'vitest'; vi.hoisted(() => { if (import.meta.vitest) { vi.mock('./x') } });",
        "import { vi } from 'vitest'; vi.mock('./dep', () => vi.hoisted(() => ({})));",
        // In place, an `import()` target is not rewritten to its path, and the call throws.
        "import { vi as tools } from 'vitest'; tools.mock(import('./dep'));",
        "import { vitest as tools } from 'vitest'; tools.unmock(await import('./dep'));",
        // Optional: where Vitest runs it depends on what else in the file it hoists.
        "import { vi } from 'vitest'; vi?.mock('./dep');",
        "import { vi } from 'vitest'; vi.mock?.('./dep');",
    ];
    for source in refused {
        let found = inventory_of(source, &[], false).0;
        assert!(found.non_hoisted_mock, "{source}");
        assert!(found.in_place_mocks.is_empty(), "{source}");
    }
    for source in [
        "import { vi } from 'vitest'; vi.mock('./dep', () => ({}));",
        "import { vi } from 'vitest'; vi.unmock('./dep');",
        "import { vi } from 'vitest'; vi.mock(import('./dep'), () => ({}));",
        "import { vi } from 'vitest'; vi.mock(await import('./dep'));",
        "import { doMock } from 'other'; doMock('./dep');",
        "const vi = { doMock() {} }; vi.doMock('./dep');",
        "import { vi } from 'vitest'; const { helper = { doMock() {} } } = vi; helper.doMock('./dep');",
        "import { vitest as vi } from 'vitest'; vi.mock('./dep');",
        "import { test, vi } from 'vitest'; (vi).mock('./dep');",
        // Vitest hoists from the top level of an in-source guard's block as from the module's.
        "import { vi } from 'vitest'; if (import.meta.vitest) { vi.mock('./dep'); vi.unmock('./x') }",
        "import { vi } from 'vitest'; function f() { if (import.meta.vitest) { vi.mock('./dep') } }",
        "import { vi } from 'vitest'; if ((import.meta.vitest)) { vi.mock('./dep') }",
        "import { vi } from 'vitest'; vi.fn(() => { if (import.meta.vitest) { vi.mock('./dep') } });",
        "import { vi } from 'vitest'; if (import.meta /* c */ .vitest) { vi.mock('./dep') }",
        "import { vi } from 'vitest'; const value = vi.hoisted(() => 1); vi.mock('./dep');",
        "import { vi as tools } from 'other'; tools.mock('./dep');",
    ] {
        let found = inventory_of(source, &[], false).0;
        assert!(!found.non_hoisted_mock, "{source}");
        assert!(found.in_place_mocks.is_empty(), "{source}");
    }
    // A top-level call through any other spelling is recorded where it runs.
    let recorded = |source: &str| {
        let found = inventory_of(source, &[], false).0;
        assert!(!found.non_hoisted_mock, "{source}");
        found
            .in_place_mocks
            .iter()
            .map(|mock| mock.callee.clone())
            .collect::<Vec<_>>()
    };
    for source in [
        "import { vi as tools } from 'vitest'; tools.mock('./dep');",
        "import { vi } from 'vitest'; vi['mock']('./dep');",
        "import * as framework from 'vitest'; framework.vitest.mock('./dep');",
    ] {
        assert_eq!(recorded(source), ["vi.mock"], "{source}");
    }
    assert_eq!(
        recorded("import { vitest as tools } from 'vitest'; tools.unmock('./dep');"),
        ["vi.unmock"]
    );
    let rewritten_global = "globalThis.vi = { doMock() {} }; vi.doMock('./dep', () => ({}));";
    assert!(
        !inventory_of(rewritten_global, &[], true).0.non_hoisted_mock,
        "{rewritten_global}"
    );
}

/// Repeated receivers share a symbol classification in every mock inventory pass.
#[test]
fn mock_aliases_classify_each_binding_once_per_module() {
    for (origin, expected_calls) in [("vitest", 5), ("./ordinary", 0)] {
        let source = format!(
            "import {{vi as tools}} from '{origin}'; import * as framework from '{origin}';
             const first = tools, second = first;
             second.mock('./a'); first.unmock('./a'); second.mock('./b', () => ({{}}));
             framework.vi.mock('./c'); framework.vitest.unmock('./c'); framework.mock('./d');
             const copy = framework; copy.vi.mock('./e');"
        );
        super::module::take_mock_bindings();
        let (found, parsed) = inventory_with_tree(&source, &[], false);
        let work = super::module::take_mock_bindings();
        assert_eq!(parsed.parse_errors, 0);
        assert!(!found.non_hoisted_mock);
        assert!(!found.unreadable_mock_factory);
        assert_eq!(found.in_place_mocks.len(), expected_calls);
        if expected_calls != 0 {
            let calls: Vec<_> = found
                .in_place_mocks
                .iter()
                .map(|m| m.callee.as_str())
                .collect();
            assert_eq!(
                calls,
                ["vi.mock", "vi.unmock", "vi.mock", "vi.mock", "vi.unmock"]
            );
        }
        assert_eq!(work, 4, "{origin}");
    }
}

#[test]
fn unreachable_fixture_extensions_do_not_refuse_the_module() {
    let found = inventory_of(
        "import { test } from 'vitest'; function unused() { return; test.extend({ db: makeDb() }); } test('a', () => {});",
        &[],
        false,
    )
    .0;
    assert!(!found.unreadable_fixture);
}

/// Imported mock factories and evaluated fixture values are distinct from their inline controls.
#[test]
fn unreadable_context_values_are_found_without_rejecting_inline_controls() {
    for source in [
        "import { vi } from 'vitest'; import { factory } from './factory'; vi.mock('./dep', factory);",
        "import { vi } from 'vitest'; vi.mock('./dep', makeFactory());",
        "import { vi } from 'vitest'; vi.mock('./dep', { spy: Boolean(true) });",
    ] {
        let found = inventory_of(source, &[], false).0;
        assert!(found.unreadable_mock_factory, "{source}");
    }
    for source in [
        "import { vi } from 'vitest'; vi.mock('./dep');",
        "import { vi } from 'vitest'; vi.mock('./dep', () => ({}));",
        "import { vi } from 'vitest'; vi.mock('./dep', { spy: true });",
        "import { vi } from 'vitest'; vi.mock('./dep', { spy: true as const });",
    ] {
        let found = inventory_of(source, &[], false).0;
        assert!(!found.unreadable_mock_factory, "{source}");
    }
    for source in [
        "import { test as base } from 'vitest'; const test = base.extend({ db: makeDb() });",
        "import { test as base } from 'vitest'; const test = base.extend({ db });",
        "import { test as base } from 'vitest'; const test = base.extend({ [makeKey()]: 1 });",
    ] {
        let found = inventory_of(source, &[], false).0;
        assert!(found.unreadable_fixture, "{source}");
    }
    for source in [
        "import { test as base } from 'vitest'; const test = base.extend({ db: 1 });",
        "import { test as base } from 'vitest'; const test = base.extend({ count: -1, nested: [-2] });",
        "import { test as base } from 'vitest'; const test = base.extend({ db: () => 1 });",
        "import { test as base } from 'vitest'; const test = base.extend('db', () => 1);",
        "import { test as base } from 'vitest'; const test = base.extend('db', 1);",
        "import { test as base } from 'vitest'; const test = base.extend('db', { auto: true }, ({}) => 1);",
    ] {
        let found = inventory_of(source, &[], false).0;
        assert!(!found.unreadable_fixture, "{source}");
    }

    for source in [
        "import { test as base } from 'vitest'; const test = base.extend('db', makeDb());",
        "import { test as base } from 'vitest'; const test = base.extend('db', { auto }, ({}) => 1);",
        "import { test as base } from 'vitest'; const name = 'db'; const test = base.extend(name, 1);",
    ] {
        let found = inventory_of(source, &[], false).0;
        assert!(found.unreadable_fixture, "{source}");
    }
}

/// A fixture refusal follows a derived test API through the project-module export cache.
#[test]
fn unreadable_fixture_in_an_imported_test_api_is_retained() {
    let (found, _) = inventory_of(
        "import { test } from './fixture'; test('a', () => {});",
        &[ (
            "fixture.ts",
            "import { test as base } from 'vitest'; export const test = base.extend({ db: makeDb() });",
        ) ],
        false,
    );
    assert!(found.unreadable_fixture);
}

/// A clean derived test API stays a test API when a later helper extends it with unreadable data.
#[test]
fn unreadable_fixture_on_an_imported_derived_test_api_is_retained() {
    let (found, _) = inventory_of(
        "import { test } from './fixture'; test('a', () => {});",
        &[
            ("base.ts", "import { test as base } from 'vitest'; export const test = base.extend({ db: () => 1 });"),
            ("fixture.ts", "import { test as base } from './base'; export const test = base.extend({ db: makeDb() });"),
        ],
        false,
    );
    assert!(found.unreadable_fixture);
}

/// Renamed and default fixture builders preserve their refusal marker for importers.
#[test]
fn renamed_and_default_unreadable_fixture_exports_are_retained() {
    for (exported, imported) in [
        (
            "const test = base.extend({ db: makeDb() }); export { test as it };",
            "import { it as test } from './fixture';",
        ),
        (
            "const test = base.extend({ db: makeDb() }); export default test;",
            "import test from './fixture';",
        ),
    ] {
        let (found, _) = inventory_of(
            &format!("{imported} test('a', () => {{}});"),
            &[(
                "fixture.ts",
                &format!("import {{ test as base }} from 'vitest'; {exported}"),
            )],
            false,
        );
        assert!(found.unreadable_fixture, "{exported}");
    }
}

/// A star export excludes the default fixture refusal along with the default value itself.
#[test]
fn star_exports_do_not_forward_default_fixture_refusals() {
    let (found, _) = inventory_of(
        "import test from './barrel'; test('a', () => {});",
        &[
            (
                "fixture.ts",
                "import { test as base } from 'vitest'; const test = base.extend({ db: makeDb() }); export default test;",
            ),
            (
                "barrel.ts",
                "export * from './fixture'; export { test as default } from 'vitest';",
            ),
        ],
        false,
    );
    assert!(!found.unreadable_fixture);
}

/// Starred named exports and explicitly re-exported defaults retain their fixture refusals.
#[test]
fn forwarded_unreadable_fixture_exports_are_retained() {
    for (fixture, barrel, imported) in [
        (
            "import { test as base } from 'vitest'; export const test = base.extend({ db: makeDb() });",
            "export * from './fixture';",
            "import { test } from './barrel';",
        ),
        (
            "import { test as base } from 'vitest'; const test = base.extend({ db: makeDb() }); export default test;",
            "export { default } from './fixture';",
            "import test from './barrel';",
        ),
    ] {
        let (found, _) = inventory_of(
            &format!("{imported} test('a', () => {{}});"),
            &[("fixture.ts", fixture), ("barrel.ts", barrel)],
            false,
        );
        assert!(found.unreadable_fixture, "{barrel}");
    }
}

/// An erased type import cannot carry a runtime fixture refusal into its importer.
#[test]
fn type_only_imports_do_not_propagate_fixture_refusals() {
    let (found, _) = inventory_of(
        "import { test } from 'vitest'; import { type Fixture } from './fixture'; test('a', () => {});",
        &[ (
            "fixture.ts",
            "import { test as base } from 'vitest'; export type Fixture = { db: number }; export const test = base.extend({ db: makeDb() });",
        ) ],
        false,
    );
    assert!(!found.unreadable_fixture);
}

/// A non-registration export from a helper with an unreadable fixture stays unrelated.
#[test]
fn unrelated_runtime_imports_do_not_propagate_fixture_refusals() {
    let (found, _) = inventory_of(
        "import { test } from './fixture'; test('a', () => {});",
        &[ (
            "fixture.ts",
            "import { test as base } from 'vitest'; export const extended = base.extend({ db: makeDb() }); export const test = base;",
        ) ],
        false,
    );
    assert!(!found.unreadable_fixture);
}

#[test]
fn wrappers_are_found_to_a_fixpoint_across_modules() {
    let helpers = "import { it } from 'vitest'\n\
                   export function shared(name) { it(name, () => {}) }\n\
                   export const twice = (name) => { shared(name); shared(name) }";
    let (found, _) = inventory_of(
        "import { describe } from 'vitest'\n\
         import { twice as run } from './again'\n\
         import './side'\n\
         describe('s', () => { run('x') })",
        &[
            ("helpers.ts", helpers),
            ("again.ts", "export { twice } from './helpers'"),
            (
                "side.ts",
                "import { test } from 'vitest'\ntest('loaded', () => {})",
            ),
        ],
        false,
    );
    let kinds: Vec<_> = found.sites.iter().map(|site| site.kind).collect();
    assert_eq!(
        kinds,
        [
            SiteKind::Registers(Registers::Suite),
            SiteKind::Wrapper(Reach::Tasks)
        ]
    );
    assert_eq!(found.sites[1].provenance, Provenance::Wrapper);
    assert_eq!(
        found.loads.len(),
        1,
        "the bare import of a registering module"
    );
    // A wrapper of this module is found too, through a second wrapper.
    let local = sites(
        "import { test } from 'vitest'\n\
         function one() { test('a', () => {}) }\n\
         const two = () => one()\n\
         two()",
        &[],
        false,
    );
    assert_eq!(
        local,
        [
            "test@2:18 ",
            "wrapper@3:19  via-wrapper",
            "wrapper@4:1  via-wrapper"
        ]
    );
}

/// A function returning a registration function is a wrapper: its call and every call through what
/// it returns are sites, here and in an importer. A wrapper's other results, a type read and a
/// nested function's return are not registration functions, and an API returned through a local
/// alias (`selected`) is not read.
#[test]
fn calls_through_a_returned_registration_function_are_sites() {
    let local = sites(
        "import { test } from 'vitest'\n\
         function make() { return test.extend({ n: 1 }) }\n\
         async function later() { return test }\n\
         const it = make()\n\
         const lateIt = await later()\n\
         it('a', () => {})\n\
         lateIt('b', () => {})\n\
         make().skip('c', () => {})",
        &[],
        false,
    );
    assert_eq!(
        local,
        [
            "wrapper@4:12  via-wrapper",
            "wrapper@5:22  via-wrapper",
            "wrapper@6:1  via-wrapper",
            "wrapper@7:1  via-wrapper",
            "wrapper@8:8 ().skip via-wrapper",
            "wrapper@8:1  via-wrapper"
        ]
    );
    let factories = "import { test } from 'vitest'\n\
                     export const arrow = () => test.extend({ n: 1 })\n\
                     export function holder() { return { it: test } }\n\
                     export function selected(flag) { const t = test.extend({}); return flag ? t : t.skip }";
    let imported = sites(
        "import { arrow, holder, selected } from './factories'\n\
         const it = arrow()\n\
         const { it: held } = holder()\n\
         it('a', () => {})\n\
         held('b', () => {})\n\
         selected(true)('c', () => {})",
        &[("factories.ts", factories)],
        false,
    );
    assert_eq!(
        imported,
        [
            "wrapper@2:12  via-wrapper",
            "wrapper@3:22  via-wrapper",
            "wrapper@4:1  via-wrapper",
            "wrapper@5:1  via-wrapper"
        ]
    );
    let controls = sites(
        "import { expect, test } from 'vitest'\n\
         import { run } from './run'\n\
         function inner() { const nested = () => test.extend({}); return 1 }\n\
         function typed() { return null as unknown as typeof test }\n\
         const value = inner()\n\
         const t = typed()\n\
         t('x', () => {})\n\
         const { stderr } = await run()\n\
         expect(stderr).toBe('')\n\
         test('kept', () => { expect(value).toBe(1) })\n\
         function wrapped() { return run() }\n\
         const { exitCode } = await wrapped()\n\
         expect(exitCode).toBe(0)",
        &[(
            "run.ts",
            "import { onTestFinished } from 'vitest'\n\
             export async function run() { onTestFinished(() => {}); return { stderr: '' } }",
        )],
        false,
    );
    assert_eq!(
        controls,
        [
            "wrapper@8:26  via-wrapper",
            "test@10:1 ",
            "wrapper@11:29  via-wrapper",
            "wrapper@12:28  via-wrapper"
        ]
    );
}

/// A returned value that consumes the registration value (`typeof`, a comparison, a template, a
/// call argument, the left of `&&`, a compound assignment, a member the dialect does not know such as `.name`), one read
/// through a local alias or a conditional, a member of a factory or of its result, or a return after
/// a return makes no factory; a branch of `||`, a sequence's last expression, an array element or a
/// call of a factory does.
#[test]
fn only_a_returned_value_that_may_be_the_registration_value_makes_a_factory() {
    let consumed = sites(
        "import { test } from 'vitest'\n\
         function supports() { return typeof test === 'function' }\n\
         function named() { return `${test.name}` }\n\
         function first() { return test && 1 }\n\
         function later() { return 1; return test.extend({}) }\n\
         function passed() { return String(test) }\n\
         function title() { return test.name }\n\
         function size() { return test.skip.length }\n\
         function aliased() { const n = test.name; const m = n; return m }\n\
         function chosen(f) { const n = f ? test.name : test.skip.name; return n }\n\
         function alias() { const a = test.skip; return a }\n\
         function factory() { return test.extend({}) }\n\
         function label() { return factory.name }\n\
         function member() { return factory().name } function summed() { let r = ''; return r += test }\n\
         supports(); named(); first(); later(); passed(); title(); size(); aliased()\n\
         chosen(true); alias(); label(); member(); summed()\n\
         test('kept', () => {})",
        &[],
        false,
    );
    // `member` calls the factory, so its body registers: a wrapper by the body, not its return.
    assert_eq!(
        consumed,
        [
            "wrapper@14:28  via-wrapper",
            "wrapper@16:33  via-wrapper",
            "test@17:1 "
        ]
    );
    let retained = sites(
        "import { test } from 'vitest'\n\
         function either(x) { return x || test } function assigned() { let r; return r ??= test }\n\
         function last() { return (0, test) }\n\
         function list() { return [test] }\n\
         function chained() { return list() }\n\
         either(0)('a', () => {})\n\
         last()('b', () => {})\n\
         list()[0]('c', () => {})\n\
         chained()[0]('d', () => {})\n\
         assigned()('e', () => {})",
        &[],
        false,
    );
    assert_eq!(
        retained,
        [
            "wrapper@5:29  via-wrapper",
            "wrapper@6:10 () via-wrapper",
            "wrapper@6:1  via-wrapper",
            "wrapper@7:7 () via-wrapper",
            "wrapper@7:1  via-wrapper",
            "wrapper@8:1  via-wrapper",
            "wrapper@9:1  via-wrapper",
            "wrapper@10:11 () via-wrapper",
            "wrapper@10:1  via-wrapper"
        ]
    );
}

/// Each `await` of an API builder asks once whether its argument holds the API, so nesting stays
/// linear.
#[test]
fn nested_awaits_of_the_api_are_read_in_linear_time() {
    let mut value = String::from("test");
    for _ in 0..40 {
        value = format!("await test.skipIf({value})");
    }
    let source = format!(
        "import {{ test }} from 'vitest'\nasync function make() {{ return {value} }}\ntest('a', () => {{}})"
    );
    let started = std::time::Instant::now();
    assert_eq!(sites(&source, &[], false), ["test@3:1 "]);
    assert!(started.elapsed() < std::time::Duration::from_secs(2));
}

/// A factory returning a factory's result is found however many levels down the API is returned,
/// even when every level already registers and so is a wrapper from the first pass.
#[test]
fn factories_returning_factories_are_found_at_any_depth() {
    let source = "import { test } from 'vitest'
function leaf() { test('leaf', () => {}); return test }
function middle() { test('middle', () => {}); return leaf() }
function outer() { test('outer', () => {}); return middle() }
const t = await outer()
t('returned', () => {})";
    let found = sites(source, &[], false);
    assert!(
        found.iter().any(|site| site.starts_with("wrapper@6:1 ")),
        "{found:?}"
    );
}

/// Consecutive `await`s do not rescan the rest of the chain at each level.
#[test]
fn consecutive_awaits_of_the_api_are_read_in_linear_time() {
    let source = format!(
        "import {{ test }} from 'vitest'\nconst t = {}test\ntest('a', () => {{}})",
        "await ".repeat(10_000)
    );
    let started = std::time::Instant::now();
    let found = std::thread::Builder::new()
        .stack_size(crate::lang::limits::EXTRACTION_STACK_BYTES)
        .spawn(move || sites(&source, &[], false))
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(found, ["test@3:1 "]);
    assert!(started.elapsed() < std::time::Duration::from_secs(2));
}

/// A function expression named inside a `const` is a wrapper under either name, and a module that
/// re-exports any name of a registering module registers when it loads.
#[test]
fn a_wrapper_is_called_by_either_name_and_loads_pass_through_re_exports() {
    let (named, _) = inventory_of(
        "import { run } from './named'\nrun()",
        &[(
            "named.ts",
            "import { test } from 'vitest'\nexport const run = function inner() { test('a', () => {}) }",
        )],
        false,
    );
    assert_eq!(named.sites.len(), 1);
    assert_eq!(named.sites[0].kind, SiteKind::Wrapper(Reach::Tasks));
    let (loaded, _) = inventory_of(
        "import './barrel'",
        &[
            ("barrel.ts", "export { x } from './side'"),
            (
                "side.ts",
                "import { test } from 'vitest'\ntest('loaded', () => {})\nexport const x = 1",
            ),
        ],
        false,
    );
    assert_eq!(
        loaded.loads.len(),
        1,
        "the barrel loads the registering module"
    );
}

/// An inline exported builder contributes load only through a proved direct initialized call.
#[test]
fn inline_exported_builder_load_requires_the_program_call() {
    for (before, binding, after, loads) in [
        ("", "const", "run('eager', () => {});", 1),
        ("", "const", "(run)('eager', () => {});", 1),
        ("", "const", "", 0),
        ("", "const", "if (false) run('guarded', () => {});", 0),
        ("", "const", "run?.('optional', () => {});", 0),
        (
            "",
            "const",
            "const result = run('initializer', () => {});",
            0,
        ),
        ("", "let", "run('writable', () => {});", 0),
        ("run('too early', () => {});", "const", "", 0),
    ] {
        let producer = format!(
            "import {{ test }} from 'vitest'; {before} \
             export {binding} run = (0, test.extend({{}})); {after}"
        );
        let (found, _) = inventory_of("import './producer'", &[("producer.ts", &producer)], false);
        assert_eq!(found.loads.len(), loads, "{producer}");
    }
}

/// Under globals, a free registration function read as a value is an escape, as an imported one is.
#[test]
fn a_free_registration_function_read_as_a_value_escapes_under_globals() {
    let main = "[test].forEach((t) => t('a', () => {}))";
    assert_eq!(inventory_of(main, &[], true).0.escapes.len(), 1);
    assert!(inventory_of(main, &[], false).0.escapes.is_empty());
}

#[test]
fn a_call_handed_a_registration_function_may_register() {
    let found = sites(
        "import { it } from 'vitest'\nconst only = filterable(it)\nonly('a', () => {})",
        &[],
        false,
    );
    assert_eq!(found, ["wrapper@3:1  via-wrapper"]);
}

#[test]
fn registration_functions_read_as_values_are_escapes() {
    let (found, _) = inventory_of(
        "import { test } from 'vitest'\n\
         ;[test].forEach((t) => t('a', () => {}))\n\
         run(test.skip)\n\
         export { test }\n\
         typeof test",
        &[],
        false,
    );
    let escapes: Vec<_> = found
        .escapes
        .iter()
        .map(|escape| escape.text.as_str())
        .collect();
    assert_eq!(escapes, ["test", "test.skip"]);
}

#[test]
fn positions_are_where_v8_places_the_call() {
    let (found, source) = inventory_of(
        "import { test } from 'vitest'\n\
         test.skip('a', () => {})\n\
         test.each([\n  [1],\n])\n('b', () => {})\n\
         test('c', () => {})",
        &[],
        false,
    );
    let lines = Lines::new(&source);
    let at = |offset| lines.position(&source, offset);
    // The member's property, the `(` after a call callee (and its start), the callee.
    assert_eq!(at(found.sites[0].position), (2, 6));
    assert_eq!(at(found.sites[1].position), (6, 1));
    assert_eq!(at(found.sites[1].from), (3, 1));
    assert_eq!(found.sites[0].from, found.sites[0].position);
    assert_eq!(at(found.sites[2].position), (7, 1));
}

#[test]
fn labels_name_what_surrounds_a_site() {
    let (found, _) = inventory_of(
        "import { test, describe } from 'vitest'\n\
         describe('s', () => {\n\
           for (const x of xs) { if (x) test('a', () => {}) }\n\
           xs.forEach(() => { try { test('b', () => {}) } catch {} })\n\
         })\n\
         function later() { test('c', () => {}) }",
        &[],
        false,
    );
    let labels: Vec<_> = found.sites.iter().map(|site| site.labels.clone()).collect();
    assert_eq!(
        labels,
        [
            vec![],
            vec![Label::Conditional, Label::Loop, Label::RegistrationBody],
            vec![Label::Try, Label::Callback, Label::RegistrationBody],
            vec![Label::Function],
        ]
    );
}

#[test]
fn titles_are_read_when_the_source_spells_them() {
    let (found, _) = inventory_of(
        "import { test } from 'vitest'\n\
         test('plain', () => {})\n\
         test(`template`, () => {})\n\
         test(`a ${b}`, () => {})\n\
         test(name, () => {})",
        &[],
        false,
    );
    let titles: Vec<_> = found
        .sites
        .iter()
        .map(|site| site.title.as_deref())
        .collect();
    assert_eq!(titles, [Some("plain"), Some("template"), None, None]);
}

/// A title past the text limit is not read: every test a suite holds copies its title.
#[test]
fn a_title_past_the_text_limit_is_not_read() {
    let at = "0".repeat(crate::lang::limits::MAX_TEXT_BYTES);
    let (found, _) = inventory_of(
        &format!(
            "import {{ describe, test }} from 'vitest'\n\
             describe('{at}', () => {{}})\n\
             describe('{at}0', () => {{}})\n\
             test(`{at}0`, () => {{}})"
        ),
        &[],
        false,
    );
    let titles: Vec<_> = found
        .sites
        .iter()
        .map(|site| site.title.as_ref().map(String::len))
        .collect();
    assert_eq!(titles, [Some(at.len()), None, None]);
}

#[test]
fn hooks_carry_their_timing_and_registration_values_are_recorded() {
    let (found, _) = inventory_of(
        "import { test, aroundEach } from 'vitest'\n\
         const my = test.extend({})\n\
         aroundEach(async (run) => { await run() })",
        &[],
        false,
    );
    assert_eq!(
        found.sites[0].kind,
        SiteKind::Registers(Registers::Hook(HookTiming::AroundEach))
    );
    assert_eq!(found.registration_values.len(), 1);
}

#[test]
fn a_module_outside_the_root_is_not_followed() {
    let dir = tempfile::tempdir().unwrap();
    let inner = dir.path().join("inner");
    fs::create_dir_all(&inner).unwrap();
    fs::write(
        dir.path().join("helper.ts"),
        "import { it } from 'vitest'\nexport function shared() { it('a', () => {}) }",
    )
    .unwrap();
    let main = "import { shared } from '../helper'\nshared()";
    let path = inner.join("a.test.ts");
    fs::write(&path, main).unwrap();
    let parsed = parse(&path, main).unwrap();
    fn setting(root: &Path) -> Setting<'_> {
        Setting {
            dialect: &DIALECT,
            globals: false,
            root,
            major: crate::framework::Formatting::Unknown,
        }
    }
    let mut modules = Modules::default();
    let outside = inventory(
        Input::new(&path, main, &parsed, setting(&inner)),
        &mut modules,
    );
    assert!(outside.sites.is_empty());
    let inside = inventory(
        Input::new(&path, main, &parsed, setting(dir.path())),
        &mut Modules::default(),
    );
    assert_eq!(inside.sites.len(), 1);
}

/// One run's module cache serves projects with and without globals, each reading its own way.
#[test]
fn a_shared_helper_is_read_under_each_projects_globals() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("helper.ts"),
        "export function register() { test('a', () => {}) }",
    )
    .unwrap();
    let main = "import { register } from './helper'\nregister()";
    let path = dir.path().join("a.test.ts");
    fs::write(&path, main).unwrap();
    let parsed = parse(&path, main).unwrap();
    let setting = |globals| Setting {
        dialect: &DIALECT,
        globals,
        root: dir.path(),
        major: crate::framework::Formatting::Unknown,
    };
    let mut modules = Modules::default();
    let without = inventory(
        Input::new(&path, main, &parsed, setting(false)),
        &mut modules,
    );
    assert!(without.sites.is_empty());
    let with = inventory(
        Input::new(&path, main, &parsed, setting(true)),
        &mut modules,
    );
    assert_eq!(with.sites.len(), 1, "the helper registers under globals");
}

/// A module the depth limit cut short is read again from nearer the test file.
#[test]
fn a_lookup_cut_by_the_depth_limit_is_not_cached() {
    let dir = tempfile::tempdir().unwrap();
    let links = crate::inventory::MAX_DEPTH + 2;
    for link in 0..links {
        fs::write(
            dir.path().join(format!("c{link}.ts")),
            format!("export {{ register }} from './c{}'", link + 1),
        )
        .unwrap();
    }
    fs::write(
        dir.path().join(format!("c{links}.ts")),
        "import { test } from 'vitest'\nexport function register() { test('a', () => {}) }",
    )
    .unwrap();
    let setting = Setting {
        dialect: &DIALECT,
        globals: false,
        root: dir.path(),
        major: crate::framework::Formatting::Unknown,
    };
    let mut modules = Modules::default();
    let mut read = |name: &str, main: &str| {
        let path = dir.path().join(name);
        fs::write(&path, main).unwrap();
        let parsed = parse(&path, main).unwrap();
        inventory(Input::new(&path, main, &parsed, setting), &mut modules)
            .sites
            .len()
    };
    assert_eq!(
        read("far.test.ts", "import { register } from './c0'\nregister()"),
        0
    );
    assert_eq!(
        read(
            "near.test.ts",
            "import { register } from './c3'\nregister()"
        ),
        1
    );
}

#[test]
fn every_export_form_carries_a_wrapper() {
    let (found, _) = inventory_of(
        "import { renamed, fromBarrel } from './barrel'\n\
         import byDefault from './default'\n\
         import anonymous from './anonymous'\n\
         renamed()\nfromBarrel()\nbyDefault()\nanonymous()",
        &[
            (
                "helpers.ts",
                "import { it } from 'vitest'\n\
                 function shared() { it('a', () => {}) }\n\
                 const arrow = () => it('b', () => {})\n\
                 export { shared as renamed }\n\
                 export { arrow as fromBarrel }",
            ),
            ("barrel.ts", "export * from './helpers'"),
            (
                "default.ts",
                "import { it } from 'vitest'\nfunction named() { it('c', () => {}) }\nexport default named",
            ),
            (
                "anonymous.ts",
                "import { it } from 'vitest'\nexport default function () { it('d', () => {}) }",
            ),
        ],
        false,
    );
    assert_eq!(found.sites.len(), 4, "{:?}", found.sites);
    assert!(found
        .sites
        .iter()
        .all(|site| site.kind == SiteKind::Wrapper(Reach::Tasks)));
}

/// The kind and line of every wrapper call in `main`, in source order.
fn wrapper_calls(main: &str, files: &[(&str, &str)]) -> Vec<String> {
    sites(main, files, false)
        .into_iter()
        .filter(|site| site.contains("wrapper@"))
        .map(|site| site.split(':').next().unwrap().to_owned())
        .collect()
}

/// A wrapper whose body registers only hooks may register only hooks; one test in it, a call of a
/// wrapper that registers tests, or a registration function read as a value widens it.
#[test]
fn a_wrapper_registers_hooks_only_until_its_body_may_register_a_test() {
    let header = "import { test, beforeEach, afterEach, describe } from 'vitest'\n";
    let hooks = "function setup() { beforeEach(() => {}); afterEach(() => {}) }\n";
    assert_eq!(
        wrapper_calls(
            &format!("{header}{hooks}setup()\ndescribe('s', () => {{ setup() }})"),
            &[]
        ),
        ["hook-wrapper@3", "hook-wrapper@4"]
    );
    let widened = [
        "function setup() { beforeEach(() => {}); test('t', () => {}) }\n",
        "function tests() { test('t', () => {}) }\nfunction setup() { beforeEach(() => {}); tests() }\n",
        "function setup() { beforeEach(() => {}); [test].forEach((declare) => declare('t', () => {})) }\n",
    ];
    for body in widened {
        let calls = wrapper_calls(&format!("{header}{body}setup()"), &[]);
        assert_eq!(
            calls.last().unwrap().split('@').next(),
            Some("wrapper"),
            "{body}"
        );
    }
}

/// Only an unused plain result can discard the return value of a proved hook registration.
#[test]
fn hook_initializer_results_cannot_supply_an_unknown_registration_value() {
    let header = "import {beforeEach} from 'vitest';\n";
    for declaration in [
        "const stop = beforeEach(() => {})",
        "let stop = beforeEach(() => {})",
        "var stop = beforeEach(() => {})",
    ] {
        assert_eq!(
            wrapper_calls(
                &format!("{header}function setup(){{{declaration}}}\nsetup()"),
                &[]
            ),
            ["hook-wrapper@3"],
            "{declaration}"
        );
    }
    for declaration in [
        "const stop = beforeEach(() => {}); return stop",
        "const stop = beforeEach(() => {}); stop()",
        "const {stop} = beforeEach(() => {})",
        "const stop = beforeEach(unknown)",
        "const stop = unknown(); beforeEach(() => {})",
        "using stop = beforeEach(() => {})",
    ] {
        assert_eq!(
            wrapper_calls(
                &format!("{header}function setup(){{{declaration}}}\nsetup()"),
                &[]
            ),
            ["wrapper@3"],
            "{declaration}"
        );
    }
}

/// A wrapper is hooks-only only when its body runs nothing else: each other call, read, operator,
/// spread or default may run project code that registers a test the analysis does not see.
#[test]
fn a_hooks_only_wrapper_runs_nothing_but_hooks() {
    let files = [
        (
            "cases.ts",
            "import { test } from 'vitest'\nexport function cases() { test('hidden', () => {}) }",
        ),
        (
            "hooks.ts",
            "import { beforeEach } from 'vitest'\nexport default function () { beforeEach(() => {}) }",
        ),
        (
            "open.ts",
            "import { beforeEach } from 'vitest'\nexport default (run) => { beforeEach(() => {}); run() }",
        ),
    ];
    assert_eq!(
        wrapper_calls(
            "import hooks from './hooks'\nimport open from './open'\nhooks()\nopen(() => {})",
            &files
        ),
        ["hook-wrapper@3", "wrapper@4"]
    );
    let header = "import { beforeEach, afterEach, test } from 'vitest'; import * as v from 'vitest'\nimport * as helpers from './cases'\n\
                  const local = { cases() { test('hidden', () => {}) }, get read() { test('hidden', () => {}); return 0 } }\n";
    let closed = "function setup(timeout) { let n = 0; const state = { n, list: [n, 'a'], at: `t` }; \
                  if (timeout) { beforeEach(() => {}, 1000) } else afterEach(() => {}); return state }\nsetup()";
    assert_eq!(
        wrapper_calls(&format!("{header}{closed}"), &files),
        ["hook-wrapper@5"]
    );
    let async_closed =
        "async function setup() { const unset = undefined; v.beforeEach(() => {}); return }\nsetup()";
    assert_eq!(
        wrapper_calls(&format!("{header}{async_closed}"), &files),
        ["hook-wrapper@5"]
    );
    for open in [
        "function setup() { beforeEach(() => {}); local.cases() }",
        "function setup(run) { beforeEach(() => {}); run() }",
        "function setup({ n }) { beforeEach(() => {}) }",
        "function setup() { beforeEach(() => {}); local.read }",
        "function setup() { const n = local.read; beforeEach(() => {}) }",
        "function setup() { beforeEach(() => {}, local.read) }",
        "function setup() { beforeEach(...[() => {}]) }",
        "function setup(n) { if (n + 1) beforeEach(() => {}) }",
        "function setup() { beforeEach(() => {}); return `${local.read}` }",
        "function setup() { beforeEach(() => {}); for (const n of [0]) {} }",
        "let setup = () => { beforeEach(() => {}) }; setup = helpers.cases",
        "function hooks() { beforeEach(() => {}) }; let setup = hooks; setup = helpers.cases",
        "async function setup() { beforeEach(() => {}); return local }",
        "const setup = async (n) => beforeEach(() => {}, n)",
        "function setup() { const config = globalConfig; beforeEach(() => {}, config) }",
        "function setup(timeout) { beforeEach(() => {}, timeout) }",
        "var setup = function () { beforeEach(() => {}) }; var setup = helpers.cases",
    ] {
        assert_eq!(
            wrapper_calls(&format!("{header}{open}\nsetup()"), &files),
            ["wrapper@5"],
            "{open}"
        );
    }
    for open in [
        "function setup() { beforeEach(() => {}); helpers.cases() }",
        "function setup(n = helpers.cases()) { beforeEach(() => {}) }",
        "function setup() { (helpers.cases() ? beforeEach : beforeEach)(() => {}) }",
    ] {
        assert_eq!(
            wrapper_calls(&format!("{header}{open}\nsetup()"), &files),
            ["wrapper@4", "wrapper@5"],
            "{open}"
        );
    }
    let rewritten = "let api = v; api = { beforeEach: helpers.cases }; function setup() { api.beforeEach(() => {}) }\nsetup()";
    assert_eq!(
        wrapper_calls(&format!("{header}{rewritten}"), &files),
        ["wrapper@4", "wrapper@5"]
    );
}

/// A name's value is known only when one declaration binds it and nothing writes it: each way of
/// replacing it reaches the helper reading it, and a type annotation is not a second declaration.
#[test]
fn a_binding_rewritten_any_way_may_register_tests() {
    let files = [
        (
            "cases.ts",
            "import { test } from 'vitest'\nexport function cases() { test('hidden', () => {}) }",
        ),
        (
            "hooks.ts",
            "import { beforeEach } from 'vitest'\nexport const hook = beforeEach",
        ),
    ];
    let header = "import { beforeEach } from 'vitest'; import * as v from 'vitest'\nimport { cases } from './cases'\nimport { hook } from './hooks'\n";
    for (closed, open, sites) in [
        (
            "const kept: Function = beforeEach",
            "kept(() => {})",
            ["hook-wrapper@6"].as_slice(),
        ),
        (
            "let moved = beforeEach; moved = cases; const kept = moved",
            "kept(() => {})",
            &["wrapper@5", "wrapper@6"],
        ),
        (
            "const { beforeEach: picked } = v; picked = cases",
            "picked(() => {})",
            &["wrapper@5", "wrapper@6"],
        ),
        (
            "var kept = beforeEach; var { run: kept } = { run: cases }",
            "kept(() => {})",
            &["wrapper@5", "wrapper@6"],
        ),
        (
            "var kept = beforeEach; var [kept] = [cases]",
            "kept(() => {})",
            &["wrapper@5", "wrapper@6"],
        ),
        (
            "const kept = beforeEach; eval('kept')",
            "kept(() => {})",
            &["wrapper@5", "wrapper@6"],
        ),
        (
            "const kept = beforeEach; (eval)('kept')",
            "kept(() => {})",
            &["wrapper@5", "wrapper@6"],
        ),
    ] {
        assert_eq!(
            wrapper_calls(
                &format!("{header}{closed}\nfunction setup() {{ {open} }}\nsetup()"),
                &files
            ),
            sites,
            "{closed}"
        );
    }
    // An imported hook keeps the hook's argument rule, inside a helper and at the call.
    let imported = |body: &str| format!("{header}\nfunction setup(n) {{ {body} }}\nsetup(1)");
    assert_eq!(
        wrapper_calls(&imported("hook(() => {}, 1000)"), &files)
            .last()
            .map(String::as_str),
        Some("hook-wrapper@6")
    );
    assert_eq!(
        wrapper_calls(&imported("hook(() => {}, n)"), &files)
            .last()
            .map(String::as_str),
        Some("wrapper@6")
    );
    assert_eq!(
        wrapper_calls(&format!("{header}const n = 1\nhook(() => {{}}, n)"), &files),
        ["wrapper@5"]
    );
    assert_eq!(
        wrapper_calls(&format!("{header}hook`${{cases()}}`"), &files),
        ["wrapper@4", "wrapper@4"]
    );
    // `declare` gives a name no value, in each of its forms.
    for declared in [
        "declare const g: number",
        "declare function g(): number",
        "declare class g {}",
    ] {
        assert_eq!(
            wrapper_calls(&format!("{header}{declared}\nfunction setup() {{ const n = g; beforeEach(() => {{}}) }}\nsetup()"), &files),
            ["wrapper@6"],
            "{declared}"
        );
    }
}

/// Every declaration of a binding counts: a `var` naming a parameter or a catch binding is that
/// binding, and it holds what it was handed until the `var` runs. A type sharing a name does not.
#[test]
fn a_var_naming_a_parameter_or_catch_binding_may_register_tests() {
    let files = [(
        "cases.ts",
        "import { test } from 'vitest'\nexport function cases() { test('hidden', () => {}) }",
    )];
    let header = "import { test, beforeEach } from 'vitest'\nimport { cases } from './cases'\n";
    let body = "hook(() => {}); var hook = beforeEach";
    for source in [
        format!("function setup(hook) {{ {body} }}"),
        format!("const setup = function (hook) {{ {body} }}"),
        format!("const setup = (hook) => {{ {body} }}"),
        format!("const o = {{ setup(hook) {{ {body} }} }}"),
        format!("function setup(hook = cases) {{ {body} }}"),
        format!("function setup({{ hook }}) {{ {body} }}"),
        format!("function setup({{ a: [hook] }}) {{ {body} }}"),
        format!("try {{ throw cases }} catch (hook) {{ {body} }}"),
        format!("class K {{ constructor(private hook) {{ {body} }} }}"),
        format!("class K {{ constructor(readonly hook = cases) {{ {body} }} }}"),
    ] {
        assert_eq!(
            wrapper_calls(&format!("{header}{source}"), &files)
                .first()
                .map(String::as_str),
            Some("wrapper@3"),
            "{source}"
        );
    }
    for source in [
        "type t = number; const t = test; t('x', () => {})",
        "const t = test; type t = number; t('x', () => {})",
        "interface t { a: 1 }; const t = test; t('x', () => {})",
        "function other(hook) { return hook }; var hook = beforeEach; hook(() => {})",
        "const other = (hook) => hook; var hook = beforeEach; hook(() => {})",
    ] {
        assert_eq!(
            wrapper_calls(&format!("{header}{source}"), &files),
            Vec::<String>::new(),
            "{source}"
        );
    }
}

/// A namespace alias anything rewrites may hold anything, and so may all that is read from it.
#[test]
fn a_rewritten_namespace_alias_may_register_tests() {
    let files = [(
        "cases.ts",
        "import { test } from 'vitest'\nexport function cases() { test('hidden', () => {}) }",
    )];
    let header = "import * as v from 'vitest'\nimport { cases } from './cases'\n";
    let rewritten = "let api = v; api = { beforeEach: cases }\n";
    for read in [
        "api.beforeEach(() => {})",
        "api.test('x', () => {})",
        "api.describe('s', () => {})",
        "const b = api.beforeEach; b(() => {})",
        "const { beforeEach: b } = api; b(() => {})",
        "const other = api; other.beforeEach(() => {})",
        "(1 ? api.test : api.it)('x', () => {})",
    ] {
        assert_eq!(
            wrapper_calls(&format!("{header}{rewritten}{read}"), &files),
            ["wrapper@4"],
            "{read}"
        );
        assert_eq!(
            wrapper_calls(&format!("{header}const api = v\n{read}"), &files),
            Vec::<String>::new(),
            "{read}"
        );
    }
    assert_eq!(
        wrapper_calls(
            &format!("{header}var api = v; var api = {{ beforeEach: cases }}\napi.beforeEach(() => {{}})"),
            &files
        ),
        ["wrapper@4"]
    );
}

/// A namespace alias nothing rewrites is the namespace in the module importing it: a member reads
/// as it does on a local alias, and what is not a registration adds no site.
#[test]
fn a_namespace_alias_stays_the_namespace_across_an_export() {
    let exporting = "import * as v from 'vitest'\nimport { beforeEach } from 'vitest'\n\
                     const local = v\nexport const kept = v\nexport { v as renamed }\n\
                     export { local }\nexport default v\nexport const hook = beforeEach\n\
                     export let moved = v; moved = {}";
    let files = [
        ("api.ts", exporting),
        (
            "cast.ts",
            "import * as v from 'vitest'\nexport default v as any",
        ),
        (
            "paren.ts",
            "import * as v from 'vitest'\nexport default (v)",
        ),
        ("barrel.ts", "export { kept as viaBarrel } from './api'"),
        ("star.ts", "export * from './api'"),
    ];
    let found = |main: String| -> Vec<String> {
        sites(&main, &files, false)
            .into_iter()
            .map(|site| site.split(':').next().unwrap().to_owned())
            .collect()
    };
    for (import, read, site) in [
        (
            "{ kept } from './api'",
            "kept.test('x', () => {})",
            "test@2",
        ),
        (
            "{ renamed } from './api'",
            "renamed.test('x', () => {})",
            "test@2",
        ),
        (
            "{ local } from './api'",
            "local.test('x', () => {})",
            "test@2",
        ),
        ("api from './api'", "api.test('x', () => {})", "test@2"),
        ("api from './cast'", "api.test('x', () => {})", "test@2"),
        ("api from './paren'", "api.test('x', () => {})", "test@2"),
        (
            "{ viaBarrel } from './barrel'",
            "viaBarrel.test('x', () => {})",
            "test@2",
        ),
        (
            "{ kept } from './star'",
            "kept.test('x', () => {})",
            "test@2",
        ),
        (
            "{ kept } from './api'",
            "kept.beforeEach(() => {})",
            "BeforeEach@2",
        ),
        (
            "{ kept } from './api'",
            "const t = kept.test; t('x', () => {})",
            "test@2",
        ),
        (
            "{ kept } from './api'",
            "const { test: t } = kept; t('x', () => {})",
            "test@2",
        ),
        (
            "{ moved } from './api'",
            "moved.test('x', () => {})",
            "wrapper@2",
        ),
    ] {
        assert_eq!(found(format!("import {import}\n{read}")), [site], "{read}");
    }
    for read in ["kept.expect(1).toBe(1)", "kept.vi.fn()"] {
        assert_eq!(
            found(format!("import {{ kept }} from './api'\n{read}")),
            Vec::<String>::new(),
            "{read}"
        );
    }
    assert_eq!(
        wrapper_calls(
            "import { kept } from './api'\nfunction setup() { kept.beforeEach(() => {}) }\nsetup()",
            &files
        ),
        ["hook-wrapper@3"]
    );
    assert_eq!(
        wrapper_calls("import { hook } from './api'\nhook(() => {})", &files),
        ["hook-wrapper@2"]
    );
}

/// A star forwards the namespace only when nothing else in the module may be the source of the
/// name; otherwise the name may hold anything. A wrapper forwards as it always did.
#[test]
fn a_star_forwards_the_namespace_only_as_the_only_source_of_the_name() {
    let noop = "{ test() {} }";
    let found = |barrel: &str| -> Vec<String> {
        let files = [
            (
                "api.ts",
                "import * as v from 'vitest'\nexport const kept = v",
            ),
            ("noop.ts", "export const kept = { test() {} }"),
            ("barrel.ts", barrel),
        ];
        sites(
            "import { kept } from './barrel'\nkept.test('x', () => {})",
            &files,
            false,
        )
        .into_iter()
        .map(|site| site.split(':').next().unwrap().to_owned())
        .collect()
    };
    for visible in [
        "export * from './api'",
        "export * from './api'\nexport const other = 1",
        "export * from './api'\nexport * from './noop'",
    ] {
        assert_eq!(found(visible), ["test@2"], "{visible}");
    }
    for spelled in [
        format!("export * from './api'\nexport const kept = {noop}"),
        format!("export const kept = {noop}\nexport * from './api'"),
        "export * from './api'\nexport function kept() {}".to_owned(),
        "export * from './api'\nexport class kept {}".to_owned(),
        "export * from './api'\nexport enum kept { a }".to_owned(),
        "export * from './api'\nexport namespace kept { export function test() {} }".to_owned(),
        format!("export * from './api'\nexport const {{ kept }} = {{ kept: {noop} }}"),
        format!("export * from './api'\nconst o = {noop}\nexport {{ o as kept }}"),
        "export * from './api'\nexport { kept } from './noop'".to_owned(),
        "export * from './api'\nexport * as kept from './noop'".to_owned(),
        "export * from './api'\nexport type kept = number".to_owned(),
        "export * from './api'\nexport interface kept { a: 1 }".to_owned(),
        "export * from './api'\ntype o = number\nexport { o as kept }".to_owned(),
        "export * from './api'\ntype o = number\nexport type { o as kept }".to_owned(),
        "export * from './api'\nexport declare const kept: number".to_owned(),
        "export * from './noop'\nexport * from './api'".to_owned(),
    ] {
        assert_eq!(found(&spelled), ["wrapper@2"], "{spelled}");
    }
    // A wrapper that registers is never lost to a name spelled beside the star.
    let files = [
        (
            "cases.ts",
            "import { test } from 'vitest'\nexport function run() { test('x', () => {}) }",
        ),
        (
            "barrel.ts",
            "export * from './cases'\ntype o = number\nexport { o as run }",
        ),
    ];
    assert_eq!(
        wrapper_calls("import { run } from './barrel'\nrun()", &files),
        ["wrapper@2"]
    );
}

/// What follows a `return` or `throw` in its statement list never runs, so it registers nothing;
/// a function declared there is hoisted, and any other way past a statement stays reachable.
#[test]
fn a_statement_after_an_exit_registers_nothing() {
    let header = "import { describe, test } from 'vitest'\n";
    let found = |source: &str| -> Vec<String> {
        sites(&format!("{header}{source}"), &[], false)
            .into_iter()
            .map(|site| site.split(':').next().unwrap().to_owned())
            .collect()
    };
    let t = "test('t', () => {})";
    for dead in [
        format!("describe('s', () => {{ return; {t} }})"),
        format!("describe('s', () => {{ throw new Error('x'); {t} }})"),
        format!("describe('s', () => {{ return; {{ {t} }} }})"),
        format!("describe('s', () => {{ return; if (1) {{ {t} }} }})"),
        format!("describe('s', () => {{ return; describe('d', () => {{ {t} }}) }})"),
        format!("describe('s', () => {{ return; const run = () => {{ {t} }}; run() }})"),
    ] {
        assert_eq!(found(&dead), ["suite@2"], "{dead}");
    }
    assert_eq!(
        wrapper_calls(
            &format!("{header}function setup() {{ return; {t} }}\nsetup()"),
            &[]
        ),
        Vec::<String>::new()
    );
    for live in [
        format!("describe('s', () => {{ {t}; return }})"),
        format!("describe('s', () => {{ if (1) return; {t} }})"),
        format!("describe('s', () => {{ try {{ return }} finally {{ {t} }} }})"),
        format!("describe('s', () => {{ switch (1) {{ case 1: return; {t} }} }})"),
    ] {
        assert_eq!(found(&live), ["suite@2", "test@2"], "{live}");
    }
    assert_eq!(
        wrapper_calls(
            &format!("{header}function setup() {{ helper(); return; function helper() {{ {t} }} }}\nsetup()"),
            &[]
        ),
        ["wrapper@2", "wrapper@3"]
    );
}

/// A name re-exported directly from the API's module is the API in its importers, unless another
/// source wins it: a name spelled beside the star, or a star before it. Nothing else adds a site.
#[test]
fn the_api_re_exported_from_its_own_module_is_the_api() {
    let found = |utility: &str, read: &str| -> Vec<String> {
        let files = [
            ("utility.ts", utility),
            ("barrel.ts", "export * from './utility'"),
            ("named.ts", "export { test as check } from './utility'"),
            ("other.ts", "export const value = 1"),
            ("holder.ts", "export function test() {}"),
        ];
        sites(read, &files, false)
            .into_iter()
            .map(|site| site.split(':').next().unwrap().to_owned())
            .collect()
    };
    let call = "import { test } from './utility'\ntest('x', () => {})";
    for (utility, read, site) in [
        ("export { test } from 'vitest'", call, "test@2"),
        ("export { it as test } from 'vitest'", call, "test@2"),
        ("export * from 'vitest'", call, "test@2"),
        (
            "export * from 'vitest'\nexport * from './other'",
            call,
            "test@2",
        ),
        (
            "export * from 'vitest'\nexport * from './holder'",
            call,
            "test@2",
        ),
        (
            "export type * from './other'\nexport * from 'vitest'",
            call,
            "test@2",
        ),
        (
            "export * from 'vitest'\nexport const other = 1",
            call,
            "test@2",
        ),
        (
            "export * from 'vitest'",
            "import { beforeEach } from './utility'\nbeforeEach(() => {})",
            "BeforeEach@2",
        ),
        (
            "export * from 'vitest'",
            "import { test } from './barrel'\ntest('x', () => {})",
            "test@2",
        ),
        (
            "export { test } from 'vitest'",
            "import { check } from './named'\ncheck('x', () => {})",
            "test@2",
        ),
        (
            "export * as api from 'vitest'",
            "import { api } from './utility'\napi.test('x', () => {})",
            "test@2",
        ),
        (
            "export * from './other'\nexport * from 'vitest'",
            call,
            "wrapper@2",
        ),
        (
            "export * from 'react'\nexport * from 'vitest'",
            call,
            "wrapper@2",
        ),
        (
            "export * from 'vitest'\nexport function test() {}",
            call,
            "wrapper@2",
        ),
        (
            "export * from 'vitest'\ntype o = 1\nexport { o as test }",
            call,
            "wrapper@2",
        ),
    ] {
        assert_eq!(found(utility, read), [site], "{utility}");
    }
    for (utility, read) in [
        (
            "export { expect, vi } from 'vitest'",
            "import { expect } from './utility'\nexpect(1)",
        ),
        (
            "export * from 'vitest'",
            "import { expect } from './utility'\nexpect(1)",
        ),
        (
            "export * as api from 'vitest'",
            "import { api } from './utility'\napi.expect(1)",
        ),
        ("export { test } from 'other'", call),
        ("export type { test } from 'vitest'", call),
        ("export { type test } from 'vitest'", call),
        ("export type * from 'vitest'", call),
        (
            "export type * as api from 'vitest'",
            "import { api } from './utility'\napi.test('x', () => {})",
        ),
    ] {
        assert_eq!(found(utility, read), Vec::<String>::new(), "{utility}");
    }
}

/// A hook read as a global is the API until the module writes that global, under any spelling of
/// its key; a key only known when it runs may be that global.
#[test]
fn a_global_the_module_writes_may_register_tests() {
    let calls = |source: &str| -> Vec<String> {
        sites(source, &[], true)
            .into_iter()
            .filter(|site| site.contains("wrapper@"))
            .map(|site| site.split(':').next().unwrap().to_owned())
            .collect()
    };
    let call = "function setup() { beforeEach(() => {}) }\nsetup()";
    assert_eq!(calls(call), ["hook-wrapper@2"]);
    for write in [
        "globalThis.beforeEach = () => {}",
        "global.beforeEach = () => {}",
        "globalThis['beforeEach'] = () => {}",
        "globalThis[process.argv[2]] = () => {}",
        "({ beforeEach: globalThis.beforeEach } = { beforeEach() {} })",
        "[globalThis.beforeEach] = [() => {}]",
        "for (globalThis.beforeEach of [() => {}]) {}",
        "globalThis.beforeEach++",
        "(globalThis).beforeEach = () => {}",
        "(globalThis.beforeEach) = () => {}",
        "window.beforeEach = () => {}",
        "self.beforeEach = () => {}",
    ] {
        assert_eq!(
            calls(&format!("{write}\n{call}")),
            ["wrapper@2", "wrapper@3"],
            "{write}"
        );
    }
    for unrelated in [
        "globalThis.other = 1",
        "globalThis['other'] = 1",
        "globalThis['*'] = 1",
        "const local = {}; local.beforeEach = 1",
        "const globalThis = {}; globalThis.beforeEach = 1",
    ] {
        assert_eq!(
            calls(&format!("{unrelated}\n{call}")),
            ["hook-wrapper@3"],
            "{unrelated}"
        );
    }
}

/// Reach is a fixpoint over recursion: two hooks-only wrappers calling each other stay hooks-only,
/// and a test in either widens both, whichever is declared first.
#[test]
fn recursive_wrappers_take_the_widest_reach_of_their_cycle() {
    let header = "import { test, beforeEach } from 'vitest'\n";
    let pair = |extra: &str| {
        format!(
            "{header}function a(n) {{ beforeEach(() => {{}}); if (n) b(0) }}\n\
             function b(n) {{ beforeEach(() => {{}}); {extra}if (n) a(0) }}\n\
             a(2)\nb(2)"
        )
    };
    assert_eq!(
        wrapper_calls(&pair(""), &[]),
        [
            "hook-wrapper@2",
            "hook-wrapper@3",
            "hook-wrapper@4",
            "hook-wrapper@5"
        ]
    );
    assert_eq!(
        wrapper_calls(&pair("test('t', () => {}); "), &[]),
        ["wrapper@2", "wrapper@3", "wrapper@4", "wrapper@5"]
    );
}

/// An alias of a wrapper, and a value a call handed a registration function returns, follow the
/// wrapper's final reach: an alias taken before the wrapper widened is widened with it.
#[test]
fn an_alias_follows_its_wrapper_and_a_derived_value_may_register_tests() {
    let header = "import { it, test, beforeEach } from 'vitest'\n";
    let calls = wrapper_calls(
        &format!(
            "{header}const early = setup\n\
             function setup() {{ beforeEach(() => {{}}); helper() }}\n\
             function helper() {{ test('t', () => {{}}) }}\n\
             early()"
        ),
        &[],
    );
    assert_eq!(calls.last().map(String::as_str), Some("wrapper@5"));
    let derived = wrapper_calls(
        &format!("{header}const filterable = (t) => t\nfilterable(it)('x', () => {{}})"),
        &[],
    );
    assert_eq!(derived, ["wrapper@3"]);
}

/// A project namespace re-export transports the module's eager effect, while its member stays
/// unproved as a registration function.
#[test]
fn namespace_reexport_keeps_load_effect_without_forwarding_builder() {
    let mut files = [
        (
            "builder.ts",
            include_str!("../../fixtures/oracle/stored-builder-forwarding-load/builder.ts"),
        ),
        (
            "helper.ts",
            include_str!("../../fixtures/oracle/stored-builder-forwarding-load/helper.ts"),
        ),
        ("barrel.ts", "export * as fixture from './bridge'"),
        ("bridge.ts", ""),
        (
            "deferred.ts",
            "import { test } from 'vitest'; export const api = { run() { test('deferred', () => {}) } }",
        ),
        (
            "bridge.js",
            include_str!(
                "../../fixtures/oracle/stored-builder-forwarding-load/namespace-js-bridge.js"
            ),
        ),
        (
            "decorated/bridge.ts",
            include_str!("../../fixtures/oracle/stored-builder-forwarding-load/decorated/bridge.ts"),
        ),
        (
            "decorated/tsconfig.json",
            include_str!("../../fixtures/oracle/stored-builder-forwarding-load/decorated/tsconfig.json"),
        ),
    ];
    let source = "import { test } from 'vitest'\n\
                  import { fixture } from './barrel'\n\
                  fixture.run('unproved member', () => {})\n\
                  test('retained', () => {})";
    for (bridge, loads) in [
        ("export * as nested from './helper'", &[30][..]),
        ("export * as js from './bridge.js'", &[30][..]),
        ("export { run } from './helper'", &[30][..]),
        ("export * from './helper'", &[30][..]),
        ("import './helper'", &[30][..]),
        (
            "import { run } from './helper'; export const alias = run",
            &[30][..],
        ),
        (
            "import * as api from './helper'; export const alias = api.run",
            &[30][..],
        ),
        (
            "export * from './helper'; export { api } from './deferred'",
            &[30][..],
        ),
        ("import { type run } from './helper'", &[][..]),
        ("import { run } from './helper'", &[][..]),
        (
            "import { run } from './helper'; export type Signature = typeof run",
            &[][..],
        ),
        ("export { type run } from './helper'", &[][..]),
    ] {
        files[3].1 = bridge;
        let (found, parsed) = inventory_with_tree(source, &files, false);
        assert_eq!(parsed.parse_errors, 0);
        assert_eq!(found.loads, loads, "{bridge}");
        assert_eq!(found.sites.len(), 1, "{bridge}");
        assert_eq!(found.sites[0].kind, SiteKind::Registers(Registers::Test));
        assert_eq!(found.sites[0].title.as_deref(), Some("retained"));
    }
    let mut retained = files.to_vec();
    retained.push((
        "tsconfig.json",
        include_str!("../../fixtures/oracle/stored-builder-forwarding-load/retained/tsconfig.json"),
    ));
    for (bridge, loads) in [
        ("import { run } from './helper'", &[30][..]),
        ("import { type run } from './helper'", &[30][..]),
        ("export { type run } from './helper'", &[][..]),
        ("export type { run } from './helper'", &[][..]),
        ("import type { run } from './helper'", &[][..]),
    ] {
        retained[3].1 = bridge;
        let (found, parsed) = inventory_with_tree(source, &retained, false);
        assert_eq!(parsed.parse_errors, 0);
        assert_eq!(found.loads, loads, "{bridge}");
        assert_eq!(found.sites.len(), 1);
    }
    files[3].1 = "export * as nested from './helper'";
    let unused = "import { fixture } from './barrel'; import { test } from 'vitest'; test('retained', () => {});";
    let (found, _) = inventory_with_tree(unused, &files, false);
    assert!(found.loads.is_empty());
    assert_eq!(found.sites.len(), 1);
}

/// What an imported wrapper registers crosses modules and barrel re-exports.
#[test]
fn an_imported_wrapper_keeps_its_reach_through_re_exports() {
    let files = [
        (
            "server.ts",
            "import { beforeAll, afterAll } from 'vitest'\n\
             export function setupServer() { beforeAll(() => {}); afterAll(() => {}) }",
        ),
        (
            "cases.ts",
            "import { test } from 'vitest'\nexport function cases() { test('t', () => {}) }",
        ),
        (
            "barrel.ts",
            "export { setupServer } from './server'\n\
             export { cases as named } from './cases'\n\
             export * from './cases'",
        ),
        (
            "aliases.ts",
            "import { beforeEach } from 'vitest'\nimport { cases } from './cases'\n\
             export const kept = beforeEach\nlet moved = beforeEach\nmoved = cases\nexport { moved }",
        ),
    ];
    // A hook alias exported as is stays hooks-only; one reassigned may hold anything.
    assert_eq!(
        wrapper_calls(
            "import { kept, moved } from './aliases'\nkept(() => {})\nmoved(() => {})",
            &files
        ),
        ["hook-wrapper@2", "wrapper@3"]
    );
    // Arguments are evaluated before the call: one that runs code may register a test.
    assert_eq!(
        wrapper_calls(
            "import { setupServer } from './server'\nimport * as h from './cases'\n\
             setupServer('a', () => {})\nsetupServer(h.cases())\nsetupServer`${h.cases()}`",
            &files
        ),
        [
            "hook-wrapper@3",
            "wrapper@4",
            "wrapper@4",
            "wrapper@5",
            "wrapper@5"
        ]
    );
    assert_eq!(
        wrapper_calls(
            "import { setupServer, cases, named } from './barrel'\nsetupServer()\ncases()\nnamed()",
            &files
        ),
        ["hook-wrapper@2", "wrapper@3", "wrapper@4"]
    );
    assert_eq!(
        wrapper_calls(
            "import { setupServer } from './server'\nsetupServer()",
            &files
        ),
        ["hook-wrapper@2"]
    );
}

/// Only a call of a hooks-only wrapper, or of an alias of it, is hooks-only: a member of it, read
/// or destructured, or a call of what it returns is any value, which may register a test.
#[test]
fn a_member_of_a_hooks_only_wrapper_may_register_tests() {
    let files = [(
        "setup.ts",
        "import { beforeEach, test } from 'vitest'\n\
         export function setup() { beforeEach(() => {}) }\n\
         setup.test = test",
    )];
    assert_eq!(
        wrapper_calls(
            "import { setup } from './setup'\nconst alias = setup\nconst member = setup.test\n\
             setup()\nalias()\nsetup.test('hidden', () => {})\nmember('also', () => {})",
            &files
        ),
        ["hook-wrapper@4", "hook-wrapper@5", "wrapper@6", "wrapper@7"]
    );
    assert_eq!(
        wrapper_calls(
            "import { setup } from './setup'\nconst { test: register } = setup\n\
             const [first] = setup\nsetup()\nregister('hidden', () => {})\nfirst()",
            &files
        ),
        ["hook-wrapper@4", "wrapper@5", "wrapper@6"]
    );
}

/// A hooks-only helper calling a function that only reads a registration function as a value may
/// register tests.
#[test]
fn a_helper_reading_a_registration_function_may_register_tests() {
    let files = [(
        "cases.ts",
        "import { beforeEach, test } from 'vitest'\n\
         function cases() { [test].forEach((t) => t('hidden', () => {})) }\n\
         export function setup() { beforeEach(() => {}); cases() }\n\
         export function hooks() { beforeEach(() => {}) }",
    )];
    assert_eq!(
        wrapper_calls(
            "import { setup, hooks } from './cases'\nsetup()\nhooks()",
            &files
        ),
        ["wrapper@2", "hook-wrapper@3"]
    );
}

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
    let mut modules = super::Modules::default();
    assert_eq!(modules.heap_bytes(), 0);
    modules.active.reserve(64);
    let reserved = modules.heap_bytes();
    assert!(reserved > 0);
    modules.cache.insert(
        (
            "module.ts".into(),
            (false, crate::framework::Formatting::Unknown),
        ),
        super::ModuleExports {
            names: [("named".repeat(2048), super::Export::Namespace)].into(),
            ..super::ModuleExports::default()
        },
    );
    assert!(modules.heap_bytes() > reserved);
}

/// A function held in a local wrapper's result is not proved inert.
#[test]
fn a_local_wrapper_result_holding_a_function_stays_opaque() {
    // Vitest 3.2.7, 4.1.12 and 5.1.0 register `a` through `made.run()`.
    let found = sites(
        "import { test } from 'vitest'\n\
         function make() { return { run: () => test('a', () => {}) } }\n\
         const made = make()\n\
         made.run()",
        &[],
        false,
    );
    assert!(
        found.iter().any(|site| site.starts_with("wrapper@4:")),
        "{found:?}"
    );
}

/// An exported alias of the mocking receiver or framework namespace escapes the local proof.
#[test]
fn exported_mocking_alias_escapes_receiver_proof() {
    let control = sites(
        "import { test } from 'vitest'\n\
         const run = (0, test.extend({}))\n\
         run('stored', () => {})",
        &[],
        false,
    );
    assert!(
        control.iter().any(|site| site.starts_with("wrapper@3:")),
        "{control:?}"
    );
    for escaped in [
        "import { test, vi } from 'vitest'\n\
         export const mocks = vi\n\
         const run = (0, test.extend({}))\n\
         run('stored', () => {})",
        "import { test, vi } from 'vitest'\n\
         const alias = vi\n\
         export const mocks = alias\n\
         const run = (0, test.extend({}))\n\
         run('stored', () => {})",
        "import * as vitest from 'vitest'\n\
         export const ns = vitest\n\
         const run = (0, vitest.test.extend({}))\n\
         run('stored', () => {})",
    ] {
        let found = sites(escaped, &[], false);
        assert!(
            found.is_empty(),
            "expected escaped receiver to withhold stored sequence builder proof:\n{escaped}\ngot {found:?}"
        );
    }
}

/// Providers reached in any order fold into one ordered map, and a provider stands behind no
/// recorded load only while no statement that reaches it, on any route, records one.
#[test]
fn conditional_providers_merge_in_any_order() {
    use super::ConditionalLoad;
    use std::collections::BTreeMap;
    let one = |through_namespace, provider| ConditionalLoad::One {
        through_namespace,
        provider,
    };
    let providers = |state: &ConditionalLoad| match state {
        ConditionalLoad::Multiple { providers, .. } => providers.clone(),
        other => panic!("distinct providers are a map: {other:?}"),
    };
    // The rule itself, over a plain map: what the states must agree with.
    let fold = |map: &mut BTreeMap<u64, bool>, provider: u64, recorded: bool| {
        map.entry(provider)
            .and_modify(|held| *held &= recorded)
            .or_insert(recorded);
    };
    // Two hundred reaches of up to 48 providers in a fixed scrambled order; every third reach
    // records the provider's load where it stands.
    let mut seed = 0x9e37_79b9u64;
    let mut order = Vec::new();
    for at in 0..200 {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        order.push(((seed >> 33) % 48, at % 3 == 0));
    }
    // Two routes, each taking part of the order, then both folded together.
    let (mut left, mut right) = (ConditionalLoad::None, ConditionalLoad::None);
    let (mut expected_left, mut expected_right) = (BTreeMap::new(), BTreeMap::new());
    for (at, (provider, recorded)) in order.iter().enumerate() {
        let (state, expected) = if at % 4 == 0 {
            (&mut right, &mut expected_right)
        } else {
            (&mut left, &mut expected_left)
        };
        state.absorb(&one(*recorded, *provider));
        fold(expected, *provider, *recorded);
    }
    assert_eq!(providers(&left), expected_left);
    assert_eq!(providers(&right), expected_right);
    let (mut both, mut expected_both) = (left.clone(), expected_left.clone());
    for (provider, recorded) in &expected_right {
        fold(&mut expected_both, *provider, *recorded);
    }
    both.absorb(&right);
    assert_eq!(providers(&both), expected_both);
    // The fold does not depend on which side was reached first.
    let mut reversed = right.clone();
    reversed.absorb(&left);
    assert_eq!(providers(&reversed), expected_both);

    // A namespace re-export leaves every provider behind no recorded load, and one recorded
    // path clears exactly its own provider.
    let all = left.through_namespace();
    assert!(providers(&all).values().all(|held| *held));
    let cleared = *expected_left.keys().nth(expected_left.len() / 2).unwrap();
    let mut expected = expected_left.clone();
    expected.values_mut().for_each(|held| *held = true);
    expected.insert(cleared, false);
    let mut one_cleared = all;
    one_cleared.absorb(&one(false, cleared));
    assert_eq!(providers(&one_cleared), expected);

    // Few providers still charge the map's root node, which holds eleven slots whatever it holds.
    let mut two = ConditionalLoad::None;
    two.absorb(&one(true, 1));
    two.absorb(&one(true, 2));
    use crate::memory::HeapBytes;
    assert_eq!(two.heap_bytes(), 14 * std::mem::size_of::<usize>());
    assert_eq!(one(true, 1).heap_bytes(), 0);

    // Past the cap the state keeps what it has and withholds and reports; a kept provider is
    // still cleared where a path records its load.
    let mut wide = ConditionalLoad::None;
    for provider in 0..=super::MAX_TRACKED_PROVIDERS as u64 {
        wide.absorb(&one(true, provider));
    }
    assert!(wide.withholds_unrecorded());
    assert_eq!(providers(&wide).len(), super::MAX_TRACKED_PROVIDERS);
    assert_eq!(wide.through_namespace(), wide);
    for provider in 0..super::MAX_TRACKED_PROVIDERS as u64 {
        wide.absorb(&one(false, provider));
    }
    assert!(
        wide.withholds_unrecorded(),
        "a provider past the cap may stand behind no recorded load"
    );
    // What another state stopped keeping stands behind no recorded load wherever it is folded.
    // The destination keeps a key of the wide state, so the fold stays under the cap and only
    // the carried flag withholds.
    let mut destination = one(false, 0);
    destination.absorb(&wide);
    assert!(destination.withholds_unrecorded());
}

/// A namespace that exposes the framework's test API under any export name, a NUL-prefixed one
/// included, may replace the fixture builder out of sight: the stored call is not a site.
#[test]
fn a_namespace_exposing_the_api_under_any_name_drops_the_stored_builder_site() {
    for name in ["other", "\\0other"] {
        let main = format!(
            "import {{ test }} from 'vitest'\n\
             import * as ns from './reexport'\n\
             ns['{name}'].extend = () => () => {{}}\n\
             const run = test.extend({{}})\n\
             run('stored', () => {{}})"
        );
        let reexport = format!("export {{ test as '{name}' }} from 'vitest'");
        assert_eq!(
            sites(&main, &[("reexport.ts", &reexport)], false),
            Vec::<String>::new(),
            "{name}"
        );
    }
    // A linked module that exposes no name keeps the site: its NUL-prefixed receiver marker is
    // no exposed name.
    let main = "import { test } from 'vitest'\n\
                import * as ns from './reexport'\n\
                ns['\\0other'].extend = () => () => {}\n\
                const run = test.extend({})\n\
                run('stored', () => {})";
    assert_eq!(
        sites(main, &[("reexport.ts", "export {}")], false),
        ["test@5:1 "]
    );
}

/// A builder bound through either arm of a conditional is a stored builder: an untracked receiver
/// drops every call of it, as it does a plain capture. A logical value is already a wrapper.
#[test]
fn a_builder_bound_through_a_conditional_drops_its_site() {
    let replace = (
        "replace.ts",
        "import { test } from 'vitest'\ntest.extend = () => () => {}",
    );
    let tracked = "import { test } from 'vitest'\nconst run = c ? test.extend({}) : test.extend({})\nrun('stored', () => {})";
    assert_eq!(sites(tracked, &[], false), ["test@3:1 "]);
    let replaced = tracked.replacen("\n", "\nimport './replace'\n", 1);
    assert_eq!(sites(&replaced, &[replace], false), Vec::<String>::new());
}

/// Mocking helpers that load no module keep a plain builder's site; module mocks, loaders, helper
/// results that are the namespace, the framework's API global and calls handed a receiver drop it.
#[test]
fn only_receiver_safe_mocking_calls_keep_a_stored_builder() {
    let files = [
        ("dep.ts", "export const value = 1"),
        (
            "replace.ts",
            "import { test } from 'vitest'\ntest.extend = () => () => {}",
        ),
        ("index.ts", "__vitest_index__.test.extend = () => () => {}"),
    ];
    let builder = "const run = test.extend({})\nrun('stored', () => {})";
    let case = |line: &str| {
        let source = format!("import {{ test, vi }} from 'vitest'\n{line}\n{builder}");
        sites(&source, &files, false)
    };
    for kept in [
        "const spy = vi.fn()",
        "vi.spyOn(console, 'log')",
        "vi.useFakeTimers(); vi.useRealTimers()",
        "const hoisted = vi.hoisted(() => 1)",
        "vi.stubEnv('MODE', 'test')",
        "vi['fn']()",
        "import './dep'",
        "globalThis.fetch = vi.fn()",
        "const now = vi.getRealSystemTime()",
        "const call = (cb: Function): typeof __vitest_index__ => cb()",
    ] {
        assert_eq!(case(kept), ["test@4:1 "], "{kept}");
    }
    for dropped in [
        "vi.mock('./dep')",
        "vi.mock('./dep', () => ({ value: 2 }))",
        "vi.doMock('./dep')",
        "vi.mock('vitest')",
        "await vi.importActual('./replace')",
        "await vi.importMock('./dep')",
        "vi.spyOn(test, 'extend')",
        "vi.fn(test)",
        "vi[name]()",
        "const fn = vi.fn",
        "helper(vi)",
        "void __vitest_index__",
        "void globalThis.__vitest_index__",
        "import './index'",
        "await vi.useRealTimers().importActual('./replace')",
        "const timers = vi.useFakeTimers()",
        "Reflect.get(globalThis, '__vitest_index__').test.extend = () => () => {}",
        "globalThis['__vitest_index__'].test.extend = () => () => {}",
        "const global = globalThis",
        "const key = 'k'\nglobalThis.globalThis[key].test.extend = () => () => {}",
    ] {
        assert_eq!(case(dropped), Vec::<String>::new(), "{dropped}");
    }
}

/// A demoted builder escapes at each runtime read, not where a type names it.
#[test]
fn a_demoted_builder_escapes_only_at_runtime_reads() {
    let files = [(
        "replace.ts",
        "import { test } from 'vitest'\ntest.extend = () => () => {}",
    )];
    let escapes = |line: &str| {
        let main = format!("import {{ test }} from 'vitest'\nimport './replace'\nconst run = test.extend({{}})\n{line}");
        inventory_of(&main, &files, false).0.escapes.len()
    };
    assert_eq!(escapes("type Run = typeof run"), 0);
    assert_eq!(escapes("let other: typeof run.name"), 0);
    assert_eq!(escapes("void run"), 1);
}

/// Repeated links to one module share its export summary instead of retaining a copy each.
#[test]
fn repeated_links_share_one_export_summary() {
    let files = [
        ("dep.ts", "export const a = 1\nexport const b = 2"),
        ("other.ts", "export const c = 3"),
    ];
    let summaries = |main: &str| {
        super::module::take_linked_summaries();
        inventory_of(main, &files, false);
        super::module::take_linked_summaries()
    };
    let repeated =
        "import './dep'\n".repeat(3) + "export * from './dep'\nexport { a } from './dep'";
    assert_eq!(summaries(&repeated), 1);
    assert_eq!(summaries(&(repeated + "\nimport './other'")), 2);
    // Spellings of one resolved module share it too.
    assert_eq!(summaries("import './dep'\nimport '././dep'"), 1);
}

/// A loaded module's opaque sequence builder called on load still registers, so a namespace barrel
/// forwards the load; a call deferred into a function forwards none.
#[test]
fn an_opaque_sequence_builder_called_on_load_is_an_eager_load() {
    for (call, loads) in [
        ("run('eager', () => {})", 1),
        ("export const later = () => run('deferred', () => {})", 0),
    ] {
        let producer = format!(
            "import {{ test }} from 'vitest'\nvoid [test]\n\
             export const run = (0, test.extend({{}}))\n{call}"
        );
        let files = [
            ("producer.ts", producer.as_str()),
            ("barrel.ts", "export * as helper from './producer'"),
        ];
        let (found, _) = inventory_of("import './barrel'", &files, false);
        assert_eq!(found.loads.len(), loads, "{call}");
    }
}

/// A type query names the framework API without reading it at runtime, so it leaves a stored
/// builder's receiver proof intact; a value read hands the receiver out.
#[test]
fn a_type_query_of_the_api_keeps_a_stored_builder() {
    let case = |line: &str| {
        let main = format!(
            "import {{ test, vi }} from 'vitest'\n{line}\n\
             const run = test.extend({{}})\nrun('stored', () => {{}})"
        );
        sites(&main, &[], false)
    };
    for kept in [
        "type Api = typeof test",
        "type Mock = typeof vi",
        "let spy: typeof vi.fn",
    ] {
        assert_eq!(case(kept), ["test@4:1 "], "{kept}");
    }
    assert_eq!(case("helper(test)"), Vec::<String>::new());
    assert_eq!(case("helper(vi)"), Vec::<String>::new());
}

/// A demoted builder read only while a test callback runs registers nothing Vitest collects; a
/// read at collection time still escapes.
#[test]
fn a_demoted_builder_called_inside_a_test_callback_is_no_escape() {
    let files = [(
        "replace.ts",
        "import { test } from 'vitest'\ntest.extend = () => () => {}",
    )];
    let escapes = |line: &str| {
        let main = format!(
            "import {{ test }} from 'vitest'\nimport './replace'\n\
             const run = test.extend({{}})\n{line}"
        );
        inventory_of(&main, &files, false).0.escapes.len()
    };
    assert_eq!(
        escapes("test('outer', () => { run('inner', () => {}) })"),
        0
    );
    assert_eq!(
        escapes("const later = () => run('inner', () => {})\ntest('outer', () => later())"),
        0
    );
    assert_eq!(
        escapes("run('stored', () => {})\ntest('outer', () => {})"),
        1
    );
    // A member such as `concurrent` may itself be replaced to run its callback during collection.
    assert_eq!(
        escapes("test.concurrent('outer', () => { run('inner', () => {}) })"),
        1
    );
    assert_eq!(
        escapes(
            "const register = test.concurrent\nregister('outer', () => { run('inner', () => {}) })"
        ),
        1
    );
}
