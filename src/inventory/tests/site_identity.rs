use super::*;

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
