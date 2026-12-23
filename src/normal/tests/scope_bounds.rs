use super::*;

/// A test's suites are the suite callbacks around it; an iteration callback is transparent, and any
/// other function means a caller decides what it registers.
#[test]
fn suites_around_a_test_and_the_statements_holding_it() {
    let main = "describe('outer', () => {\n\
                  const value = 1\n\
                  describe('inner', () => { test('nested', () => { expect(value).toBe(1) }) });\n\
                  [1].forEach(() => test('iterated', () => { expect(1).toBe(1) }))\n\
                })\n\
                function later() { test('inside', () => { expect(1).toBe(1) }) }\n\
                test('top', () => { expect(1).toBe(1) })";
    with_normalizer(main, &[], true, |normalizer, tree, found| {
        let site = |title: &str| {
            found
                .sites
                .iter()
                .find(|site| site.title.as_deref() == Some(title))
                .unwrap()
                .node
        };
        let suites = |title: &str| {
            normalizer
                .suites_around(site(title))
                .map(|chain| chain.len())
        };
        assert_eq!(suites("nested"), Some(2));
        assert_eq!(suites("iterated"), Some(1));
        assert_eq!(suites("top"), Some(0));
        assert_eq!(suites("inside"), None);
        let outer = normalizer.suites_around(site("nested")).unwrap()[0];
        let statements = normalizer.body_statements(outer);
        assert_eq!(
            statements.len(),
            3,
            "the declaration, the inner suite and the loop"
        );
        assert_eq!(
            normalizer.statement_in(site("nested"), Some(outer)),
            Some(statements[1])
        );
        let top = normalizer.statement_in(site("top"), None).unwrap();
        assert_eq!(tree.kind(top), "ExpressionStatement");
        assert_eq!(normalizer.statement_in(site("top"), Some(outer)), None);
        assert_no_concise_body_statements(normalizer, tree);
    });
}

fn assert_no_concise_body_statements(normalizer: &Normalizer, tree: &Tree) {
    let concise = tree
        .nodes()
        .find(|&node| {
            tree.kind(node) == "ArrowFunctionExpression"
                && tree
                    .child(node, "body")
                    .is_some_and(|body| tree.kind(body) != "BlockStatement")
        })
        .unwrap();
    assert!(normalizer.body_statements(concise).is_empty());
}

/// Options that could set `fails` without spelling it leave the expected outcome unknown: a
/// variable, a spread, a computed key, or options passed as a value. A spelled `fails` decides.
#[test]
fn an_unread_fails_option_leaves_the_outcome_unknown() {
    let main = "const flag = true\nconst o = { fails: true }\nconst key = 'fails'\n\
                test('a', { fails: flag }, () => {})\n\
                test('b', { ...o }, () => {})\n\
                test('c', { [key]: true }, () => {})\n\
                test('d', o, () => {})\n\
                test('e', { fails: false, retry: 2 }, () => {})\n\
                test('f', { fails: true, ...o }, () => {})";
    with_normalizer(main, &[], true, |normalizer, tree, found| {
        let expected: Vec<_> = found
            .sites
            .iter()
            .map(|site| {
                let arguments: Vec<NodeId> = tree
                    .list(site.node, "arguments")
                    .into_iter()
                    .flatten()
                    .collect();
                let body = *arguments
                    .iter()
                    .find(|&&argument| tree.is_function(argument))
                    .unwrap();
                normalizer
                    .options(
                        &arguments,
                        body,
                        &mut crate::normal::RepeatCount::ProjectDefault,
                    )
                    .1
            })
            .collect();
        use crate::normal::Expected::{Failure, Pass, Unknown};
        assert_eq!(
            expected,
            [Unknown, Unknown, Unknown, Unknown, Pass, Failure]
        );
    });
}

/// A timeout is not an option; an option that changes the outcome is, and `fails` inverts it.
#[test]
fn options_are_what_changes_what_a_test_checks() {
    let main = "test('a', () => {}, 1000)\n\
                test('b', { fails: true, retry: 2 }, () => {})\n\
                test('c', { skip: false, label: x }, () => {})";
    with_normalizer(main, &[], true, |normalizer, tree, found| {
        let mut options = |index: usize| {
            let node = found.sites[index].node;
            let arguments: Vec<NodeId> =
                tree.list(node, "arguments").into_iter().flatten().collect();
            let body = *arguments
                .iter()
                .find(|&&argument| tree.is_function(argument))
                .unwrap();
            normalizer.options(
                &arguments,
                body,
                &mut crate::normal::RepeatCount::ProjectDefault,
            )
        };
        assert_eq!(options(0), (vec![], crate::normal::Expected::Pass));
        let (_, expected) = options(1);
        assert_eq!(expected, crate::normal::Expected::Failure);
        let (written, expected) = options(2);
        assert_eq!(
            expected,
            crate::normal::Expected::Pass,
            "only `fails` decides"
        );
        assert!(!written.is_empty());
    });
}

/// A test whose callback assigns through a chain `links` long.
fn chain(title: &str, links: usize) -> String {
    format!(
        "test('{title}', () => {{ a = {}1 }})\n",
        "a = ".repeat(links)
    )
}

/// A form is written to a bounded depth, on a stack half a test thread's: deeper code reads as
/// itself only, and code inside the bound keeps matching.
#[test]
fn a_form_deeper_than_its_bound_equals_only_itself() {
    let main = [
        format!("{HEADER}let a\n"),
        chain("near", 200),
        chain("near again", 200),
        chain("past", 300),
        chain("past again", 300),
        chain("deep", 5_000),
    ]
    .concat();
    let (forms, repeated) = on_half_stack(move || {
        with_normalizer(&main, &[], false, |normalizer, tree, inventory| {
            let callbacks: HashMap<_, _> = test_callbacks(tree, inventory).collect();
            let forms: HashMap<_, _> = callbacks
                .iter()
                .map(|(title, &callback)| (title.clone(), normalizer.of(callback)))
                .collect();
            let repeated = normalizer.of(callbacks["deep"]) == forms["deep"];
            (forms, repeated)
        })
    });
    assert_eq!(forms.len(), 5);
    assert_eq!(forms["near"], forms["near again"]);
    assert_ne!(forms["past"], forms["past again"]);
    assert!(forms["deep"].contains("(deep "));
    assert!(repeated);
}

/// The predicates a form is decided by read code of any depth the parser admits, on the same
/// half-thread stack: a const's initializer (`creates`, `allocates`) and a function's body
/// (`binds_this`).
#[test]
fn deep_code_is_read_without_recursion() {
    let negations = "!".repeat(15_000);
    let main = format!(
        "{HEADER}const b = {negations}1\ntest('reads', () => {{ b }})\n\
         test('function', function () {{ {negations}1 }})\n"
    );
    let forms = on_half_stack(move || forms(&main, &[]));
    assert_eq!(forms.len(), 2);
}

/// Past the depth bound, rows of one table still differ by their cells: the callback is the same
/// node for every row, so its token carries what the row binds.
#[test]
fn rows_past_the_depth_bound_differ_by_their_cells() {
    let negations = "!".repeat(300);
    let main = format!(
        "{HEADER}test.each([false, true, false])('row %s', value => {{\n  \
         expect({negations}value).toBe(false)\n}})\n"
    );
    let forms = on_half_stack(move || {
        with_normalizer(&main, &[], false, |normalizer, tree, found| {
            site_forms(normalizer, tree, found.sites[0].node)
        })
    });
    assert_eq!(forms.len(), 3);
    assert!(forms
        .iter()
        .all(|form| form.as_ref().unwrap().contains("(deep ")));
    assert_eq!(forms[0], forms[2]);
    assert_ne!(forms[0], forms[1]);
}
