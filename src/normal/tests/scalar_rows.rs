use super::*;

/// Registration reachability visits each erased wrapper once, including uncached queries.
#[test]
fn unconditional_registration_wrappers_have_linear_work() {
    let owned =
        include_str!("../../../fixtures/oracle/table-cutoff-registration/wrapper-work.test.ts");
    assert_eq!(owned.matches("))!").count(), 1);
    for suffix in ["!", " as unknown", " satisfies unknown"] {
        for depth in [1, 8, 32, 64, 128] {
            let source = owned.replace("))!", &format!(")){}", suffix.repeat(depth)));
            with_normalizer(&source, &[], false, |normalizer, tree, found| {
                let site = found
                    .sites
                    .iter()
                    .find(|site| site.title.as_deref() == Some("wrapped %i"))
                    .unwrap();
                for _ in 0..2 {
                    let start = tree.wrapper_steps.get();
                    assert!(normalizer.registration_is_unconditional(site.node));
                    let visits = tree.wrapper_steps.get() - start;
                    assert!(visits <= depth * 2 + 4, "{suffix}/{depth}: {visits}");
                }
            });
        }
    }
}

/// Scheduling reads the scalar proof's actual missing-binding result without widening values.
#[test]
fn row_scalar_potential_preserves_the_existing_value_proof() {
    for (input, potential, supplied) in [
        ("parent", true, true),
        ("'child' + parent", true, true),
        ("100 / 2", true, true),
        ("100 * 2", false, false),
        ("parent * 2", false, false),
        ("unknown(parent)", false, false),
        ("unknownGlobal", false, false),
        ("-(~parent)", false, false),
        ("!parent", false, false),
        ("typeof parent", false, false),
        ("-parent", true, true),
        ("+parent", true, true),
        ("void parent", true, true),
        ("parent + (100 * 2)", false, false),
        ("(100 * 2) + parent", false, false),
        ("parent / (100 * 2)", false, false),
        ("parent / 'text'", false, false),
        ("'text' / parent", false, false),
        ("parent / 2", true, true),
        ("1 / parent", true, true),
    ] {
        let source = format!("function collection(parent) {{ const value = {input}; }}");
        with_normalizer(&source, &[], false, |normalizer, tree, _| {
            let value = tree
                .nodes()
                .find(|&node| tree.kind(node) == "VariableDeclarator")
                .and_then(|node| tree.child(node, "init"))
                .unwrap();
            let parameter = tree
                .nodes()
                .find(|&node| {
                    tree.kind(node) == "Identifier" && tree.text(node, "name") == Some("parent")
                })
                .unwrap();
            let symbol = normalizer
                .scopes
                .symbol_at(tree.span(parameter).start)
                .unwrap();
            normalizer.potential_row_bindings.insert(symbol);
            assert_eq!(normalizer.row_scalar_potential(value), potential, "{input}");
            normalizer
                .row_values
                .insert(symbol, crate::lang::Scalar::Number(1.0));
            assert_eq!(normalizer.row_scalar(value).is_some(), supplied, "{input}");
        });
    }
}

/// Ordinary tests retain completed helper and callback results across queries.
#[test]
fn parameterization_reuses_completed_reachability() {
    let source = include_str!("../../../fixtures/duplicates/parameterization-contract.test.ts");
    with_normalizer(source, &[], false, |normalizer, tree, inventory| {
        let callbacks: HashMap<_, _> = test_callbacks(tree, inventory).collect();
        let first = callbacks["zero boundary"];
        let second = callbacks["one boundary"];
        let symbol = normalizer.scopes.top_level("isPositive").unwrap();
        let helper = normalizer.scopes.declaration_node(symbol).unwrap();

        assert!(!normalizer.parameterization_uncertain(first));
        assert_eq!(
            normalizer
                .parameterization_uncertainty
                .borrow()
                .get(&helper),
            Some(&false)
        );
        assert!(!normalizer.parameterization_uncertain(second));
        let cached = normalizer.parameterization_uncertainty.borrow();
        assert_eq!(cached.get(&first), Some(&false));
        assert_eq!(cached.get(&second), Some(&false));
    });
}

/// Both entries into the owned snapshot helper cycle reach the same source-sensitive assertion.
#[test]
fn parameterization_uncertainty_follows_cycles_in_either_order() {
    let source =
        include_str!("../../../fixtures/duplicates/parameterization-inline-snapshots.test.ts");
    for names in [
        ["checkSnapshot", "assertSnapshot"],
        ["assertSnapshot", "checkSnapshot"],
    ] {
        with_normalizer(source, &[], false, |normalizer, _, _| {
            let [first, second] = names.map(|name| {
                let symbol = normalizer.scopes.top_level(name).unwrap();
                normalizer.scopes.declaration_node(symbol).unwrap()
            });
            assert!(normalizer.parameterization_uncertain(first));
            assert_eq!(
                normalizer
                    .parameterization_uncertainty
                    .borrow()
                    .get(&second),
                Some(&true)
            );
            assert!(normalizer.parameterization_uncertain(second));
        });
    }
}

/// Scalar readers keep a canonical owned string even when a pair joins across operands.
#[test]
fn nc65_scalar_concatenation_keeps_canonical_code_units() {
    let source = include_str!("../../../fixtures/oracle/lossless-strings/joined.test.ts");
    with_normalizer(source, &[], false, |normalizer, tree, _| {
        let read = tree
            .nodes()
            .filter(|&node| {
                tree.kind(node) == "Identifier" && tree.text(node, "name") == Some("key")
            })
            .last()
            .unwrap();
        let Some(crate::lang::Scalar::String(value)) = normalizer.row_scalar(read) else {
            panic!("proved primitive")
        };
        assert_eq!(value, "😀");
    });
}

/// Literal and local reads avoid the import graph; the first import still proves and caches it.
#[test]
fn nc64_import_safety_waits_for_an_import_binding() {
    let source = include_str!("../../../fixtures/oracle/row-value-tables/literal-imports.test.ts");
    let values = include_str!("../../../fixtures/oracle/row-value-tables/scalar-values.ts");
    with_normalizer(
        source,
        &[("scalar-values.ts", values)],
        false,
        |normalizer, tree, _| {
            let read = |name| {
                tree.nodes()
                    .filter(|&node| {
                        tree.kind(node) == "Identifier" && tree.text(node, "name") == Some(name)
                    })
                    .last()
                    .unwrap()
            };
            let literal = tree
                .nodes()
                .find(|&node| tree.kind(node) == "Literal" && tree.text(node, "raw") == Some("1"))
                .unwrap();
            let identity = |normalizer: &mut Normalizer, node| {
                normalizer.row_scalar(node).map(|v| v.identity())
            };
            assert_eq!(identity(normalizer, literal).as_deref(), Some("number:1"));
            assert_eq!(
                identity(normalizer, read("local")).as_deref(),
                Some("number:1")
            );
            assert_eq!(normalizer.scalar_imports_safe, None);
            assert_eq!(
                identity(normalizer, read("NUMBER")).as_deref(),
                Some("number:1")
            );
            assert_eq!(normalizer.scalar_imports_safe, Some(true));
            assert_eq!(
                identity(normalizer, read("NUMBER")).as_deref(),
                Some("number:1")
            );
        },
    );
}
