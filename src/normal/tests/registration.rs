//! Normal and trace views of one proved invocation, without admitting other nested functions.
use super::*;
use crate::lang::Declaration;

/// Completion belongs to the admitted invocation and stays conservative at every work boundary.
#[test]
fn completion_respects_invocation_roots_and_work_allowances() {
    let source = "import { test } from 'vitest';
      function run() { test('target', () => {}); }";
    crate::testing::project(source, &[], false, |_, parsed, found, normalizer| {
        assert_eq!(found.sites.len(), 1);
        let site = found.sites[0].node;
        let Declaration::Function(function) = parsed
            .scopes
            .symbol(parsed.scopes.top_level("run").unwrap())
            .declaration
        else {
            panic!("function declaration")
        };
        let proof = || crate::lang::operands::OperandProof::new(parsed, 4096);
        assert!(!normalizer.registration_operands_complete(
            site,
            &mut proof(),
            &mut HashMap::new(),
        ));

        let mut framed = Normalizer::new(
            normalizer.path,
            parsed,
            normalizer.setting,
            normalizer.structure,
        )
        .for_registration(function, HashMap::new());
        assert!(framed.registration_is_unconditional(site));
        let mut admitted = false;
        for budget in 0..=512 {
            let mut limited = crate::lang::operands::OperandProof::new(parsed, budget);
            let complete =
                framed.registration_operands_complete(site, &mut limited, &mut HashMap::new());
            assert!(!admitted || complete, "lost completion at {budget}");
            if complete {
                assert!(!limited.limited());
            }
            admitted |= complete;
        }
        assert!(admitted);
        let mut completed = HashMap::new();
        for _ in 0..2 {
            assert!(framed.registration_operands_complete(site, &mut proof(), &mut completed));
        }
    });
}

/// A deferred scalar can use only an immutable parameter of a recorded parent table.
#[test]
fn potential_parent_values_require_owned_immutable_parameters() {
    for (head, parameter, prefix, expected) in [
        ("describe.each([1, 2])('outer',", "n", "", true),
        (
            "describe.for([{value: 1}, {value: 2}])('outer',",
            "{value: n}",
            "",
            true,
        ),
        ("describe('outer',", "n", "", false),
        ("function hidden", "n", "", false),
        (
            "describe.for([{value: 1}, {value: 2}])('outer',",
            "{value: n = 0}",
            "",
            false,
        ),
        (
            "describe.for([{value: 1}, {value: 2}])('outer',",
            "{['value']: n}",
            "",
            false,
        ),
        (
            "describe.for([{value: 1}, {value: 2}])('outer',",
            "{...n}",
            "",
            false,
        ),
        ("describe.each([1, 2])('outer',", "n", "n = 3;", false),
    ] {
        let body = format!("{prefix} const value = n;");
        let declaration = if head == "function hidden" {
            format!("function hidden({parameter}) {{ {body} }}")
        } else {
            format!("{head} ({parameter}) => {{ {body} }});")
        };
        let source = format!("import {{ describe }} from 'vitest'; {declaration}");
        with_normalizer(&source, &[], false, |normalizer, tree, _| {
            let function = tree.nodes().find(|&node| tree.is_function(node)).unwrap();
            let value = tree
                .nodes()
                .find(|&node| tree.kind(node) == "VariableDeclarator")
                .and_then(|node| tree.child(node, "init"))
                .unwrap();
            normalizer.potential_suite_rows(&[function]);
            assert!(normalizer.row_scalar(value).is_none(), "{declaration}");
            assert_eq!(
                normalizer.row_scalar_potential(value),
                expected,
                "{declaration}"
            );
        });
    }
}

/// One root function permits its own registrations, binds its inputs and leaves other roots opaque.
#[test]
fn invocation_boundaries_preserve_normal_and_trace_dimensions() {
    let source = "import {test,expect} from 'vitest';
      export function run(value) {
        test('bound',()=>expect(value).toBe('x'));
        function nested(){test('opaque',()=>expect(value).toBe('x'))}
        test('shadow',(value)=>expect(value).toBe('x'));
      }
      test('literal',()=>expect('x').toBe('x'));
      test('different',()=>expect('y').toBe('x'));";
    crate::testing::project(source, &[], false, |path, parsed, found, _| {
        let tree = &parsed.tree;
        let structure = Structure::of(parsed, found);
        let exports = Exports::default();
        let setting = Setting {
            dialect: &DIALECT,
            root: path,
            exports: &exports,
            formatting: crate::framework::Formatting::Vitest5,
        };
        let Declaration::Function(function) = parsed
            .scopes
            .symbol(parsed.scopes.top_level("run").unwrap())
            .declaration
        else {
            panic!("function declaration")
        };
        let parameter = tree.list(function, "params")[0].unwrap();
        let parameter = parsed.scopes.symbol_at(tree.span(parameter).start).unwrap();
        let callbacks: HashMap<_, _> = test_callbacks(tree, found).collect();
        let site = |title| {
            found
                .sites
                .iter()
                .find(|site| site.title.as_deref() == Some(title))
                .unwrap()
                .node
        };
        let file = path.join("a.test.tsx");
        let mut ordinary = Normalizer::new(&file, parsed, setting, &structure);
        assert!(ordinary.suites_around(site("bound")).is_none());
        let literal = tree
            .nodes()
            .find(|&node| tree.kind(node) == "Literal" && tree.text(node, "value") == Some("x"))
            .unwrap();
        let binding = crate::normal::InvocationValue {
            form: ordinary.of(literal),
            shape: ordinary.shape(literal, HashMap::new(), false),
        };
        let mut framed = Normalizer::new(&file, parsed, setting, &structure)
            .for_registration(function, HashMap::from([(parameter, binding)]));
        assert_eq!(framed.suites_around(site("bound")), Some(Vec::new()));
        assert!(framed.suites_around(site("opaque")).is_none());
        assert_eq!(
            framed.of(callbacks["bound"]),
            ordinary.of(callbacks["literal"])
        );
        assert_ne!(
            framed.of(callbacks["bound"]),
            ordinary.of(callbacks["different"])
        );
        assert_ne!(
            framed.of(callbacks["bound"]),
            framed.of(callbacks["shadow"])
        );
        let trace = crate::behavior::trace(
            &mut framed,
            parsed,
            callbacks["bound"],
            HashMap::new(),
            false,
        )
        .0;
        let direct = crate::behavior::trace(
            &mut ordinary,
            parsed,
            callbacks["literal"],
            HashMap::new(),
            false,
        )
        .0;
        assert!(trace.complete && direct.complete);
        assert!(!trace.events.is_empty());
        assert_eq!(
            trace.events,
            direct.events,
            "framed={:?}; direct={:?}",
            crate::behavior::trace_text(
                &mut framed,
                parsed,
                callbacks["bound"],
                HashMap::new(),
                false,
                &mut Default::default()
            ),
            crate::behavior::trace_text(
                &mut ordinary,
                parsed,
                callbacks["literal"],
                HashMap::new(),
                false,
                &mut Default::default()
            )
        );
    });
}

/// A parameter read in a title uses only its own symbol's proved invocation value.
#[test]
fn invocation_title_values_do_not_capture_shadowed_bindings() {
    let source = "import {test} from 'vitest'; export function run(label) { test(`${label} first`,()=>{}); function nested(label){test(`${label} second`,()=>{})} }";
    crate::testing::project(source, &[], false, |_, parsed, found, _| {
        let symbol = run_parameter(parsed);
        let values = HashMap::from([(symbol, serde_json::json!("page"))]);
        let sites: Vec<_> = found
            .sites
            .iter()
            .filter(|site| site.kind == SiteKind::Registers(crate::framework::Registers::Test))
            .collect();
        assert_eq!(sites.len(), 2);
        assert_eq!(
            crate::normal::titles::title_with_bindings(parsed, sites[0].node, &values).as_deref(),
            Some("page first")
        );
        assert_eq!(
            crate::normal::titles::title_with_bindings(parsed, sites[1].node, &values),
            None
        );
    });
}

/// A title past 4,096 bytes reads as unknown, written out, through a `const` or in a template;
/// one at the limit is read. A literal value written in place is read at any length: only text
/// every reader copies again is limited.
#[test]
fn a_title_past_the_text_limit_is_unknown() {
    let at = "0".repeat(crate::lang::limits::MAX_TEXT_BYTES);
    // A function title's name: `_` and these zeros spell the limit exactly.
    let name = "0".repeat(crate::lang::limits::MAX_TEXT_BYTES - 1);
    let big = "0".repeat(65_537);
    let (half, rest) = ("0".repeat(2_500), "0".repeat(2_000));
    let source = format!(
        "import {{test}} from 'vitest'; const at = '{at}'; const past = '{at}0'; const half = '{half}'; const rest = '{rest}'; const listed = ['{half}']; const fits = {{ name: '{at}', id: 1 }}; const over = {{ name: '{at}0', id: 1 }};
         test('{at}',()=>{{}}); test('{at}0',()=>{{}});
         test(at,()=>{{}}); test(past,()=>{{}});
         test(`${{at}}`,()=>{{}}); test(`${{at}}0`,()=>{{}}); test(`0${{at}}`,()=>{{}});
         test(`{at}0`,()=>{{}}); test(`${{at}}${{at}}`,()=>{{}}); test(`${{'{at}'}}0`,()=>{{}});
         test(function _{name}(){{}},()=>{{}}); test(function _{name}0(){{}},()=>{{}});
         test([at, at],()=>{{}}); test(`${{'{big}'}}`,()=>{{}}); test(`{name}${{12}}`,()=>{{}});
         test({{a: half, b: rest}},()=>{{}}); test([listed, half],()=>{{}});
         test(fits.id,()=>{{}}); test(over.id,()=>{{}});"
    );
    crate::testing::project(&source, &[], false, |_, parsed, found, normalizer| {
        let sites: Vec<_> = found
            .sites
            .iter()
            .filter(|site| site.kind == SiteKind::Registers(crate::framework::Registers::Test))
            .collect();
        let titles: Vec<_> = sites
            .iter()
            .map(|site| crate::normal::titles::title(parsed, site.node).map(|title| title.len()))
            .collect();
        let read = Some(at.len());
        assert_eq!(
            titles,
            [
                read, None, read, None, read, None, None, None, None, None, read, None, None, None,
                None, None, None, None, None
            ]
        );
        let written = parsed.tree.list(sites[1].node, "arguments")[0].unwrap();
        let value =
            crate::normal::titles::value_with_bindings(parsed, written, 0, &mut 1, &HashMap::new());
        assert_eq!(
            value.and_then(|v| v.as_str().map(str::len)),
            Some(at.len() + 1)
        );
        // Each read of a `const` copies it again, so a long one is unknown wherever it is read.
        let read = |site: usize| {
            let argument = parsed.tree.list(sites[site].node, "arguments")[0].unwrap();
            crate::normal::titles::value_with_bindings(
                parsed,
                argument,
                0,
                &mut 256,
                &HashMap::new(),
            )
            .and_then(|v| v.as_str().map(str::len))
        };
        assert_eq!((read(2), read(3)), (Some(at.len()), None));
        // Row values are proved by their own reader, which measures a `const` the same way.
        let scalar = |site: usize, normalizer: &mut crate::normal::Normalizer| {
            let argument = parsed.tree.list(sites[site].node, "arguments")[0].unwrap();
            match normalizer.row_scalar(argument)? {
                crate::lang::Scalar::String(text) => Some(text.len()),
                _ => None,
            }
        };
        assert_eq!(
            (scalar(2, normalizer), scalar(3, normalizer)),
            (Some(at.len()), None)
        );
        // A member read copies the whole `const` object, so all its text counts.
        let member = |site: usize, normalizer: &mut crate::normal::Normalizer| {
            let argument = parsed.tree.list(sites[site].node, "arguments")[0].unwrap();
            normalizer.row_scalar(argument)
        };
        assert!(member(17, normalizer).is_some());
        assert!(member(18, normalizer).is_none());
        // One budget serves a read: naming a `const` twice spends it twice.
        assert_eq!(read(8), None);
        let pair = parsed.tree.list(sites[12].node, "arguments")[0].unwrap();
        let pair =
            crate::normal::titles::value_with_bindings(parsed, pair, 0, &mut 256, &HashMap::new());
        assert_eq!(pair, None);
        // A row reads its cells from one budget too.
        let spread = |site: usize| {
            let cells = parsed.tree.list(
                parsed.tree.list(sites[site].node, "arguments")[0].unwrap(),
                "elements",
            );
            let row = crate::normal::Row::Spread(cells.into_iter().flatten().collect());
            let (arguments, _) = crate::normal::titles::row(parsed, &row, false);
            arguments
                .iter()
                .map(|v| v.as_ref().and_then(|v| v.as_str().map(str::len)))
                .collect::<Vec<_>>()
        };
        assert_eq!(spread(12), [Some(at.len()), None]);
        // A field read after a failed whole-row read starts from the row's budget: `a` fits.
        let object = parsed.tree.list(sites[15].node, "arguments")[0].unwrap();
        let (_, fields) =
            crate::normal::titles::row(parsed, &crate::normal::Row::Whole(object, None), false);
        let fields = fields.unwrap();
        assert_eq!(
            fields.get("a").and_then(|v| v.as_str()).map(str::len),
            Some(2_500)
        );
        assert!(!fields.contains_key("b"));
        // A `const` refused as an array spends nothing: the cell after it still fits.
        assert_eq!(spread(16), [None, Some(2_500)]);
        // A template written in place copies its text once per place, so only its own length
        // limit applies to it.
        assert_eq!(read(9), Some(at.len() + 1));
        assert_eq!(read(13), None);
        // A runner argument is read within its batch's budget, every copied byte counted: the
        // literal, its copy into the template, and the trailing `0`.
        let template = parsed.tree.list(sites[9].node, "arguments")[0].unwrap();
        let within = |budget| {
            crate::normal::titles::value_within(parsed, template, &HashMap::new(), budget)
                .map(|(value, spent)| (value.as_str().map(str::len), spent))
        };
        let copied = 2 * at.len() + 1;
        assert_eq!(within(copied), Some((Some(at.len() + 1), copied)));
        assert_eq!(within(copied - 1), None);
    });
}

/// A title read through an invocation binding is limited as one written out: the binding is
/// measured before each read copies it.
#[test]
fn a_bound_title_past_the_text_limit_is_unknown() {
    let source = "import {test} from 'vitest'; export function run(label) { test(label,()=>{}) }";
    crate::testing::project(source, &[], false, |_, parsed, found, _| {
        let symbol = run_parameter(parsed);
        let site = found
            .sites
            .iter()
            .find(|site| site.kind == SiteKind::Registers(crate::framework::Registers::Test))
            .unwrap();
        let at = "0".repeat(crate::lang::limits::MAX_TEXT_BYTES);
        let title = |label: String| {
            let values = HashMap::from([(symbol, serde_json::Value::String(label))]);
            crate::normal::titles::title_with_bindings(parsed, site.node, &values).map(|t| t.len())
        };
        assert_eq!(title(at.clone()), Some(at.len()));
        assert_eq!(title(format!("{at}0")), None);
    });
}

/// The first parameter of the module's top-level `run` function.
fn run_parameter(parsed: &crate::lang::Parsed) -> crate::lang::SymbolId {
    let tree = &parsed.tree;
    let Declaration::Function(function) = parsed
        .scopes
        .symbol(parsed.scopes.top_level("run").unwrap())
        .declaration
    else {
        panic!("function")
    };
    let parameter = tree.list(function, "params")[0].unwrap();
    parsed.scopes.symbol_at(tree.span(parameter).start).unwrap()
}

/// A runner caller's title is read within a budget that counts every string the read copies,
/// not only the title it yields: an object substituted into a template copies each property.
#[test]
fn a_title_read_within_a_budget_counts_what_it_copies() {
    let long = "0".repeat(crate::lang::limits::MAX_TEXT_BYTES + 1);
    let source = format!(
        "import {{test}} from 'vitest'; const LONG = '{long}';
         test(`${{{{ a: LONG, b: LONG }}}}`,()=>{{}});"
    );
    crate::testing::project(&source, &[], false, |_, parsed, found, _| {
        let site = found
            .sites
            .iter()
            .find(|site| site.kind == SiteKind::Registers(crate::framework::Registers::Test))
            .unwrap();
        let title = parsed.tree.list(site.node, "arguments")[0].unwrap();
        // Two keys of one byte, two copies of LONG and the rendering copied into the template.
        let copied = 2 * (1 + long.len()) + "[object Object]".len();
        assert_eq!(
            crate::normal::titles::title_within(parsed, title, copied),
            Some(("[object Object]".to_owned(), copied))
        );
        assert_eq!(
            crate::normal::titles::title_within(parsed, title, copied - 1),
            None
        );
    });
}

/// Failed direct and named setup reads account for copies and identify an exhausted allowance.
#[test]
fn a_setup_value_read_keeps_its_copy_charges_on_failure() {
    use crate::normal::titles::setup_value_within;

    let source = "import {test} from 'vitest';
        const fixed = ['copied', () => {}];
        let replayed = ['copied', () => {}];
        test(['copied', () => {}], () => {});
        test(fixed, () => {});
        test(replayed, () => {});";
    crate::testing::project(source, &[], false, |_, parsed, found, _| {
        assert_eq!(found.sites.len(), 3);
        for site in &found.sites {
            let argument = parsed.tree.list(site.node, "arguments")[0].unwrap();
            let attempted = setup_value_within(parsed, argument, &HashMap::new(), 6);
            assert_eq!(attempted.value, None);
            assert_eq!(attempted.spent, 6);
            assert!(!attempted.exhausted);

            let exhausted = setup_value_within(parsed, argument, &HashMap::new(), 5);
            assert_eq!(exhausted.value, None);
            assert_eq!(exhausted.spent, 0);
            assert!(exhausted.exhausted);
        }
    });
}

/// A substitution copies its text into the template again, so a nested template is charged at
/// every level it is copied through, not only where its text is spelled.
#[test]
fn a_nested_template_is_charged_at_every_level() {
    let text = "0".repeat(1_000);
    let source = format!("import {{test}} from 'vitest'; test(`${{`${{'{text}'}}`}}`,()=>{{}});");
    crate::testing::project(&source, &[], false, |_, parsed, found, _| {
        let site = found
            .sites
            .iter()
            .find(|site| site.kind == SiteKind::Registers(crate::framework::Registers::Test))
            .unwrap();
        let title = parsed.tree.list(site.node, "arguments")[0].unwrap();
        // Spelled once, then copied into the inner and the outer template.
        let copied = 3 * text.len();
        let within = |budget| {
            crate::normal::titles::value_within(parsed, title, &HashMap::new(), budget)
                .map(|(_, spent)| spent)
        };
        assert_eq!(within(copied), Some(copied));
        assert_eq!(within(copied - 1), None);
    });
}

/// The titles of a module's test registrations, in source order.
fn test_titles(source: &str) -> Vec<Option<String>> {
    crate::testing::project(source, &[], false, |_, parsed, found, _| {
        found
            .sites
            .iter()
            .filter(|site| site.kind == SiteKind::Registers(crate::framework::Registers::Test))
            .map(|site| crate::normal::titles::title(parsed, site.node))
            .collect()
    })
}

/// A `let` title replays `=` statements its body runs before the read; every other write, branch
/// or `replaceAll` operand the replay cannot prove refuses, each just past its edge.
#[test]
fn a_let_title_replays_only_proved_writes() {
    let reads = |count: usize| "void counted;".repeat(count);
    let source = format!(
        "import {{test}} from 'vitest';
         let decided = 'a'; if ('a' === 'a') {{ decided = 'b' }} else {{ decided = 'c' }}; test(decided,()=>{{}});
         let loose = 'a'; if ('a' == 'a') {{ loose = 'b' }}; test(loose,()=>{{}});
         let numbers = 'a'; if (0 === -0) {{ numbers = 'zero' }}; test(numbers,()=>{{}});
         let later = 'a'; test(later,()=>{{}}); later = 'b';
         let composite = 'a'; composite = ['b']; test(composite,()=>{{}});
         let replaced = 'a-b-c'; replaced = replaced.replaceAll('-', '+'); test(replaced,()=>{{}});
         let dollar = 'a-b'; dollar = dollar.replaceAll('-', '$'); test(dollar,()=>{{}});
         let empty = 'ab'; empty = empty.replaceAll('', '.'); test(empty,()=>{{}});
         let escaped = 'a\\uFFFDb'; escaped = escaped.replaceAll('a', 'c'); test(escaped,()=>{{}});
         let lone = 'a\\uD800b'; lone = lone.replaceAll('a', 'c'); test(lone,()=>{{}});
         let optional = 'ab'; optional = optional?.replaceAll('a', 'c'); test(optional,()=>{{}});
         let restored = 'before'; const saved = restored; restored = 'after'; restored = saved; test(restored,()=>{{}});
         let counted = 'at the cap'; {at} test(counted,()=>{{}});
         let over = 'past the cap'; {past} test(over,()=>{{}});",
        at = reads(255),
        past = reads(256).replace("counted", "over"),
    );
    assert_eq!(
        test_titles(&source),
        [
            Some("b".to_owned()),
            None,
            Some("zero".to_owned()),
            None,
            None,
            Some("a+b+c".to_owned()),
            None,
            None,
            None,
            None,
            None,
            None,
            Some("at the cap".to_owned()),
            None,
        ]
    );
    // A module that may reach a built-in prototype may have replaced `replaceAll`; one that only
    // converts with `String` or indexes with literals cannot.
    let fold = |setup: &str| {
        test_titles(&format!(
            "import {{test, vi}} from 'vitest'; {setup} let p = 's'; p = p.replaceAll('s', 't'); test(p,()=>{{}}); test('kept',()=>{{}});"
        ))
    };
    for patch in [
        "String.prototype.replaceAll = () => 'patched';",
        "vi.spyOn(String.prototype, 'replaceAll');",
        "''.__proto__.replaceAll = () => 'patched';",
        "String['prototype'].replaceAll = () => 'patched';",
        "const S = String; S.raw;",
        "''.constructor.raw;",
        "Object.getPrototypeOf('').replaceAll = () => 'patched';",
        "const key = 'x'; ({})[key];",
        "globalThis.x = 1;",
        "Function('return 1');",
        "import('node:path');",
        "eval('1');",
    ] {
        assert_eq!(fold(patch), [None, Some("kept".to_owned())], "{patch}");
    }
    for inert in ["String.raw`a`;", "String(1);", "[1][0]; ({ a: 1 })['a'];"] {
        assert_eq!(
            fold(inert),
            [Some("t".to_owned()), Some("kept".to_owned())],
            "{inert}"
        );
    }
    // A global `eval` may assign any `let` in scope; a `const` cannot be assigned.
    assert_eq!(
        test_titles(
            "import {test} from 'vitest'; let changed = 'a'; eval('1'); test(changed,()=>{}); const kept = 'k'; test(kept,()=>{});"
        ),
        [None, Some("k".to_owned())]
    );
}

/// `replaceAll` measures what it would build before building it, so a value read in place, which
/// the copy limit does not charge, still cannot grow past the template limit.
#[test]
fn a_replace_all_value_is_measured_before_it_is_built() {
    let (fits, past) = ("0".repeat(16_384), "0".repeat(16_385));
    let source = format!(
        "import {{test}} from 'vitest'; const fits = '0000'.replaceAll('0', '{fits}'); const past = '0000'.replaceAll('0', '{past}'); test('a',()=>{{}});"
    );
    crate::testing::project(&source, &[], false, |_, parsed, _, _| {
        let tree = &parsed.tree;
        let lengths: Vec<_> = tree
            .nodes()
            .filter(|&node| tree.kind(node) == "VariableDeclarator")
            .map(|declarator| {
                let init = tree.child(declarator, "init").unwrap();
                crate::normal::titles::value_with_bindings(
                    parsed,
                    init,
                    0,
                    &mut 256,
                    &HashMap::new(),
                )
                .map(|value| value.as_str().unwrap().len())
            })
            .collect();
        assert_eq!(lengths, [Some(65_536), None]);
    });
}
