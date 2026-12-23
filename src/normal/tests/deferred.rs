use super::*;

/// Locate the initializer whose result the scalar properties inspect.
fn named_initializer(tree: &Tree, name: &str) -> NodeId {
    tree.nodes()
        .find(|&id| {
            tree.kind(id) == "VariableDeclarator"
                && tree.child(id, "id").and_then(|id| tree.text(id, "name")) == Some(name)
        })
        .and_then(|id| tree.child(id, "init"))
        .unwrap()
}

/// Representative concrete inputs for every primitive kind in the deferred proof.
fn primitive_samples() -> [crate::lang::Scalar; 7] {
    use crate::lang::Scalar;
    [
        Scalar::Number(2.0),
        Scalar::Number(f64::NAN),
        Scalar::String("row".into()),
        Scalar::Bool(true),
        Scalar::Null,
        Scalar::Undefined,
        Scalar::BigInt("1".into()),
    ]
}

/// Count-only tagged reads retain validated keys without creating row payloads.
#[test]
fn tagged_header_proofs_do_not_materialize_rows() {
    let owned =
        include_str!("../../../fixtures/oracle/table-cutoff-registration/tagged-inherited.test.ts");
    for own in [false, true] {
        let source = if own {
            owned.replace("each`value", "each`hasOwnProperty")
        } else {
            owned.to_owned()
        };
        with_normalizer(&source, &[], false, |n, tree, found| {
            let site = found
                .sites
                .iter()
                .find(|site| site.title.as_deref() == Some("row $value"))
                .unwrap();
            let callee = tree.child(site.node, "callee").unwrap();
            let (modifiers, count) = n.modifiers_with_row_limit(callee, site.member, 0);
            assert_eq!(count, Some(3));
            assert_eq!(n.materialized_table_rows.get(), 0);
            assert_eq!(
                modifiers.tagged_headers,
                [if own { "hasOwnProperty" } else { "value" }]
            );
            let body = n.callback(site.node).unwrap().function.unwrap();
            let params = tree
                .list(body, "params")
                .into_iter()
                .flatten()
                .collect::<Vec<_>>();
            assert_eq!(
                n.accepts_tagged_parameters(&params, &modifiers.tagged_headers),
                own
            );
            assert_eq!(n.materialized_table_rows.get(), 0);
        });
    }
}

/// Recorded deferred kinds follow the same operators, aliases and own-member proofs as values.
#[test]
fn deferred_scalar_kinds_preserve_concrete_results() {
    for (expression, potential) in [
        ("1 / ('prefix' + parent)", false),
        ("('prefix' + parent) / 1", false),
        ("1 / (void parent)", false),
        ("(void parent) / 1", false),
        ("(parent / 2) + 1", false),
        ("1 + (parent / 2)", false),
        ("+'prefix' + parent", false),
        ("+('prefix' + parent)", false),
        ("-('prefix' + parent)", false),
        ("1 / +(parent / 2)", true),
        ("1 / -(parent / 2)", true),
        ("1 / parent", true),
        ("'row ' + (parent / 2)", true),
        ("void parent", true),
        ("parent + (100 * 2)", false),
        ("(-parent) + 1", false),
        ("1 + (-parent)", false),
        ("(-parent) + parent", false),
        ("parent + (-parent)", false),
        ("(1 / parent) + parent", false),
        ("parent + (1 / parent)", false),
        ("(+parent) + parent", false),
        ("parent + (+parent)", false),
        ("1 / -parent", true),
    ] {
        for route in ["direct", "const", "object", "array"] {
            assert_deferred_scalar_route(expression, route, potential);
        }
    }
}

fn assert_deferred_scalar_route(expression: &str, route: &str, potential: bool) {
    let (declaration, input) = match route {
        "const" => (format!("const input = {expression};"), "input".to_owned()),
        "object" => (
            format!("const input = {{ value: {expression} }};"),
            "input.value".to_owned(),
        ),
        "array" => (
            format!("const input = [{expression}];"),
            "input[0]".to_owned(),
        ),
        _ => (String::new(), expression.to_owned()),
    };
    let source = format!("function collection(parent) {{ {declaration} const result = {input}; }}");
    with_normalizer(&source, &[], false, |n, tree, _| {
        let init = named_initializer(tree, "result");
        let parameter = tree
            .nodes()
            .find(|&id| tree.kind(id) == "Identifier" && tree.text(id, "name") == Some("parent"))
            .unwrap();
        let symbol = n.scopes.symbol_at(tree.span(parameter).start).unwrap();
        n.potential_row_bindings.insert(symbol);
        assert_eq!(
            n.row_scalar_potential(init),
            potential,
            "{route}/{expression}"
        );
        for value in primitive_samples() {
            n.row_values.insert(symbol, value);
            let concrete = n.row_scalar(init).map(|value| value.identity());
            assert_eq!(
                n.row_scalar_potential(init),
                concrete.is_some(),
                "supplied {route}/{expression}"
            );
            assert_eq!(n.row_scalar(init).map(|value| value.identity()), concrete);
        }
    });
}

/// Requirements follow resolved input identity through existing immutable read routes.
#[test]
fn deferred_requirements_keep_distinct_bindings_independent() {
    for route in ["direct", "const", "object", "array"] {
        let (declaration, left, right) = match route {
            "const" => ("const a = left; const b = right;", "a", "b"),
            "object" => ("const input = { a: left, b: right };", "input.a", "input.b"),
            "array" => ("const input = [left, right];", "input[0]", "input[1]"),
            _ => ("", "left", "right"),
        };
        for (expression, potential) in [
            (format!("(1 / {left}) + {left}"), false),
            (format!("{left} + (1 / {left})"), false),
            (format!("(-{left}) + {left}"), false),
            (format!("{left} + (-{left})"), false),
            (format!("(1 / {left}) + {right}"), true),
            (format!("{left} + (1 / {right})"), true),
            (format!("(-{left}) + {right}"), true),
            (format!("{left} + (-{right})"), true),
        ] {
            assert_deferred_binding_pair(declaration, route, &expression, potential);
        }
    }
    // The inner spelling is a different SymbolId and cannot inherit the outer Number requirement.
    with_normalizer("function collection(parent) { const original = parent; { const parent = 'row'; const result = (1 / original) + parent; } }", &[], false, |n, tree, _| {
        let function = tree.nodes().find(|&id| tree.kind(id) == "FunctionDeclaration").unwrap();
        let parameter = tree.list(function, "params")[0].unwrap();
        n.potential_row_bindings.insert(n.scopes.symbol_at(tree.span(parameter).start).unwrap());
        let result = named_initializer(tree, "result");
        assert!(n.row_scalar_potential(result));
    });
}

fn assert_deferred_binding_pair(declaration: &str, route: &str, expression: &str, potential: bool) {
    let source = format!(
        "function collection(left, right) {{ {declaration} const result = {expression}; }}"
    );
    with_normalizer(&source, &[], false, |n, tree, _| {
        let result = named_initializer(tree, "result");
        let function = tree
            .nodes()
            .find(|&id| tree.kind(id) == "FunctionDeclaration")
            .unwrap();
        let params = tree
            .list(function, "params")
            .into_iter()
            .flatten()
            .map(|id| n.scopes.symbol_at(tree.span(id).start).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(params.len(), 2);
        n.potential_row_bindings.extend(&params);
        assert_eq!(
            n.row_scalar_potential(result),
            potential,
            "{route}/{expression}"
        );
        let values = primitive_samples();
        for a in &values {
            for b in &values {
                n.row_values.insert(params[0], a.clone());
                n.row_values.insert(params[1], b.clone());
                let concrete = n.row_scalar(result).map(|v| v.identity());
                assert_eq!(
                    n.row_scalar_potential(result),
                    concrete.is_some(),
                    "supplied {route}/{expression}"
                );
                assert_eq!(n.row_scalar(result).map(|v| v.identity()), concrete);
                if !potential {
                    assert!(concrete.is_none());
                }
            }
        }
    });
}
