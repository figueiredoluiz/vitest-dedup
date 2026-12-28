//! Suite boundaries preserve local-helper expansion refusals and controls.

use super::*;

/// An imported runner that registers a hook, called inside a suite, refuses: the hook governs every
/// test in that suite, which the expansion's file-wide lifecycle does not express. Called at the top
/// level, the same runner expands.
#[test]
fn an_imported_runner_with_a_hook_inside_a_suite_refuses() {
    let runner = "import { beforeEach, expect, test } from 'vitest'\nlet ready = 0\nexport function install() {\n  beforeEach(() => {\n    ready = 1\n  })\n  test('reads', () => {\n    expect(ready).toBe(1)\n  })\n}\n";
    let expanded = |caller: &str| {
        let caller = format!(
            "import {{ describe }} from 'vitest'\nimport {{ install }} from './runner'\n{caller}"
        );
        corpora(
            &[("runner.ts", runner), ("a.test.ts", &caller)],
            &["a.test.ts"],
        )
        .remove(0)
        .tests
        .iter()
        .any(|test| test.title.as_deref() == Some("reads") && test.exclusion.is_none())
    };
    assert!(expanded("install()\n"), "the top-level call expands");
    assert!(!expanded("describe('s', () => {\n  install()\n})\n"));
}

/// A suite opens its body to the sequence only with exactly a title and a callback that takes
/// nothing: a third argument or a parameter default runs while the suite registers and can throw
/// (Vitest 5.0.5 fails collecting either), so a call inside one refuses the file's expansion.
#[test]
fn a_suite_with_options_or_parameters_refuses_the_expansion() {
    let header = "import { describe, test, expect } from 'vitest'\n";
    let helper =
        "function makeTest() {\n  test('shared', () => {\n    expect(1).toBe(1)\n  })\n}\n";
    let plain = "describe('t', () => {\n  makeTest()\n})\n";
    let expanded = |suite: &str| {
        by_title(&format!("{header}{helper}{suite}{plain}"))
            .values()
            .any(|test| test.exclusion.is_none())
    };
    assert!(
        expanded("describe('s', () => {\n  makeTest()\n})\n"),
        "the control expands"
    );
    for suite in [
        "describe('s', () => {\n  makeTest()\n}, (() => { throw new Error('boom') })())\n",
        "describe('s', () => {\n  makeTest()\n}, 1000)\n",
        "describe('s', ({ missing = (() => { throw new Error('boom') })() }) => {\n  makeTest()\n})\n",
        "describe('s', (context) => {\n  makeTest()\n})\n",
    ] {
        assert!(!expanded(suite), "{suite}");
    }
}

/// A suite that does not open its body to the sequence still runs its callback while the file is
/// collected (a skipped one too), so beside it no call expands: here the callback throws and Vitest
/// collects nothing.
#[test]
fn an_unopened_suite_beside_calls_refuses_the_expansion() {
    let header = "import { describe, test, expect } from 'vitest'\n";
    let helper =
        "function makeTest() {\n  test('shared', () => {\n    expect(1).toBe(1)\n  })\n}\n";
    let calls =
        "describe('a', () => {\n  makeTest()\n})\ndescribe('b', () => {\n  makeTest()\n})\n";
    let expanded = |extra: &str| {
        by_title(&format!("{header}{helper}{extra}{calls}"))
            .values()
            .any(|test| test.exclusion.is_none())
    };
    assert!(expanded(""), "the control expands");
    for extra in [
        "describe.skip('side', () => {\n  throw new Error('boom')\n})\n",
        "describe.each([1])('side %i', () => {\n  throw new Error('boom')\n})\n",
        "describe(String(Math.random()), () => {\n  throw new Error('boom')\n})\n",
    ] {
        assert!(!expanded(extra), "{extra}");
    }
}

/// A suite title proved from a `const` names the expanded tests even with no literal display, so
/// two calls under `left` and `right` do not collide by name.
#[test]
fn a_const_suite_title_prefixes_the_expanded_names() {
    let source = "import { describe, test, expect } from 'vitest'\nconst left = 'left'\nconst right = 'right'\n\
                  function makeTest() {\n  test('shared', () => {\n    expect(1).toBe(1)\n  })\n}\n\
                  describe(left, () => {\n  makeTest()\n})\ndescribe(right, () => {\n  makeTest()\n})\n";
    let corpus = corpora(&[("a.test.ts", source)], &["a.test.ts"]).remove(0);
    let mut names: Vec<_> = corpus
        .tests
        .iter()
        .filter(|test| test.exclusion.is_none())
        .map(|test| test.name.clone())
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            Some(vec!["left".to_owned(), "shared".to_owned()]),
            Some(vec!["right".to_owned(), "shared".to_owned()])
        ]
    );
    let collisions = owned_findings("a.test.ts", corpus)
        .findings
        .iter()
        .filter(|finding| finding.rule == Rule::DuplicateTestName)
        .count();
    assert_eq!(collisions, 0);
}

/// A helper a top-level call reaches only through another helper still reads what it reads when
/// that call runs: a `const` declared after it is uninitialized then (Vitest 5.0.5 throws), so the
/// file keeps its exclusions. With no top-level call, a suite-position call runs after the module
/// body and the same helper expands.
#[test]
fn a_nested_helper_reads_late_bindings_when_the_top_level_call_runs() {
    let header = "import { describe, test, expect } from 'vitest'\n";
    let helpers = "function run() {\n  middle()\n}\nfunction middle() {\n  test(label, () => {\n    expect(1).toBe(1)\n  })\n}\n";
    let early = format!("{header}run()\nconst label = 'late'\n{helpers}");
    assert!(by_title(&early)
        .values()
        .all(|test| test.exclusion.is_some()));
    let suite =
        format!("{header}describe('s', () => {{\n  run()\n}})\nconst label = 'late'\n{helpers}");
    let tests = by_title(&suite);
    assert!(
        tests["late"].exclusion.is_none(),
        "{:?}",
        tests["late"].exclusion
    );
}

/// A generator suite callback never runs its body, so a call inside it registers nothing and
/// the file keeps its exclusions.
#[test]
fn a_generator_suite_callback_keeps_the_file_unexpanded() {
    let header = "import { describe, test, expect } from 'vitest'\n";
    let helper = "function makeTest(label: string) {\n  test(`${label}`, () => {\n    expect(1).toBe(1)\n  })\n}\n";
    let source =
        format!("{header}{helper}describe('generator', function* () {{\n  makeTest('x')\n}})\n");
    assert!(by_title(&source)
        .values()
        .all(|test| test.exclusion.is_some()));
}

/// A `using` declaration disposes its value when the suite body ends, which runs code (Vitest
/// 5.0.5 fails collecting a non-disposable one), so a suite body holding one refuses.
#[test]
fn a_using_declaration_in_a_suite_body_refuses() {
    let header = "import { describe, test, expect } from 'vitest'\n";
    let helper = "function run() {\n  test('shared', () => {\n    expect(1).toBe(1)\n  })\n}\n";
    let expanded = |statement: &str| {
        by_title(&format!(
            "{header}{helper}describe('s', () => {{\n  {statement}\n  run()\n  run()\n}})\n"
        ))
        .values()
        .any(|test| test.exclusion.is_none())
    };
    assert!(expanded("const resource = {}"), "the control expands");
    assert!(!expanded("using resource = {}"));
}
