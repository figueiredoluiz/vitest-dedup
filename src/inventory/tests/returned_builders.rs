use super::*;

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
}

#[test]
fn calls_through_imported_registration_factories_are_sites() {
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
}

#[test]
fn unrelated_returned_values_keep_the_ordinary_test_site() {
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
}

#[test]
fn returned_registration_values_remain_callable() {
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
