use super::*;

/// The modifiers of each test registration's callee in `main`, in source order.
fn modifiers(main: &str) -> Vec<(String, bool, Vec<String>, bool)> {
    with_normalizer(main, &[], true, |normalizer, tree, found| {
        found
            .sites
            .iter()
            .map(|site| {
                let callee = tree.child(site.node, "callee").unwrap();
                let modifiers = normalizer.modifiers(callee, site.member);
                let arguments: Vec<_> = tree
                    .list(site.node, "arguments")
                    .into_iter()
                    .flatten()
                    .collect();
                let body = *arguments.last().unwrap();
                let (options, expected) = normalizer.options(
                    &arguments,
                    body,
                    &mut crate::normal::RepeatCount::ProjectDefault,
                );
                (
                    modifiers.chain,
                    modifiers.fails,
                    options,
                    expected == crate::normal::Expected::Failure,
                )
            })
            .collect()
    })
}

/// Skipping, focusing, concurrency and timeouts change when a test runs, never what it checks.
#[test]
fn scheduling_members_and_options_are_dropped() {
    let found = modifiers(
        "test('a', () => {})\n\
         it.skip('a', () => {})\n\
         test.only.concurrent('a', { timeout: 5, retry: 2 }, () => {})\n\
         test('a', 1000, () => {})\n\
         test.fails('a', () => {})\n\
         test('a', { fails: true }, () => {})\n\
         test.skipIf(ci)('a', () => {})\n\
         test('a', { tags: ['x'] }, () => {})",
    );
    let chains: Vec<_> = found.iter().map(|(chain, ..)| chain.as_str()).collect();
    assert_eq!(chains[..4], ["api:test"; 4]);
    assert_eq!(chains[4], "api:test");
    assert!(found[4].1, "`fails` inverts the outcome");
    assert!(found[5].3, "so does `{{ fails: true }}`");
    assert!(chains[6].starts_with("api:test.skipIf.("), "{}", chains[6]);
    assert!(found[..6]
        .iter()
        .all(|(_, _, options, _)| options.is_empty()));
    assert_eq!(found[7].2.len(), 1, "other options change what is checked");
}

/// Refusing to allocate a proved table preserves its chain; unsupported input remains unknown.
#[test]
fn bounded_modifiers_preserve_table_shape() {
    let inputs = [
        ("test.each([[1],,[2]])", Some(2)),
        ("test.for([[1],,[2]])", Some(2)),
        ("test.each([,])", Some(0)),
        ("test.each`n\n${1}\n${2}\n`", Some(2)),
        ("test.each`literal`", Some(1)),
        ("test.each([[1], ...xs])", None),
        ("test.each([[1], [...xs]])", None),
        ("test.each`n\n${1}x${2}\n`", None),
    ];
    for (table, count) in inputs {
        let source = format!("import {{test}} from 'vitest'; {table}('row', x => x);");
        with_normalizer(&source, &[], false, |n, tree, found| {
            let sites: Vec<_> = found
                .sites
                .iter()
                .filter(|s| s.kind == SiteKind::Registers(crate::framework::Registers::Test))
                .collect();
            assert_eq!(sites.len(), 1, "{table}");
            let callee = tree.child(sites[0].node, "callee").unwrap();
            let ordinary = n.modifiers(callee, sites[0].member);
            assert_eq!(ordinary.rows.as_ref().map(Vec::len), count, "{table}");
            for allowance in 0..=2 {
                let (bounded, refused) =
                    n.modifiers_with_row_limit(callee, sites[0].member, allowance);
                assert_eq!(refused, count.filter(|&n| n > allowance), "{table}");
                assert_eq!(
                    bounded.rows.as_ref().map(Vec::len),
                    count.filter(|n| *n <= allowance),
                    "{table}"
                );
                assert_eq!(bounded.chain, ordinary.chain, "{table}");
                assert_eq!(bounded.untabled, ordinary.untabled, "{table}");
            }
        });
    }
}

/// Late invalid table shapes refuse before any row payload is materialized.
#[test]
fn invalid_tables_do_not_materialize_row_payloads() {
    let owned =
        include_str!("../../../fixtures/oracle/table-cutoff-registration/invalid-tagged.test.ts")
            .replace("\r\n", "\n");
    assert_eq!(
        owned.matches("test.each`value\n${1}\n${2}\n${3}x`").count(),
        1
    );
    for source in [
        owned.to_owned(),
        owned.replace(
            "test.each`value\n${1}\n${2}\n${3}x`",
            "test.each([[1], [2], [3,,4]])",
        ),
    ] {
        with_normalizer(&source, &[], false, |normalizer, tree, found| {
            let tables = found
                .sites
                .iter()
                .filter(|site| {
                    site.kind == SiteKind::Registers(crate::framework::Registers::Test)
                        && !site.chain.is_empty()
                })
                .collect::<Vec<_>>();
            assert_eq!(tables.len(), 1);
            let site = tables[0];
            let callee = tree.child(site.node, "callee").unwrap();
            for allowance in [0, 1, 3, 8] {
                let (modifiers, count) =
                    normalizer.modifiers_with_row_limit(callee, site.member, allowance);
                assert!(modifiers.rows.is_none() && count.is_none());
                assert_eq!(normalizer.materialized_table_rows.get(), 0, "{allowance}");
            }
        });
    }
}

/// A literal row is the test its callback is with the row's values written in.
#[test]
fn literal_table_rows_bind_into_the_callback() {
    let main = "test.each([[1, 'a'], [2, 'b']])('row %s', (n, s) => { expect(n).toBe(1); expect(s).toBe('a') })\n\
                test('spelled', () => { expect(1).toBe(1); expect('a').toBe('a') })\n\
                test.for([{ n: 1 }])('object', ({ n }) => { expect(n).toBe(1) })\n\
                test('object spelled', () => { expect(1).toBe(1) })\n\
                test.each([[make()]])('created twice', (value) => { use(value); use(value) })\n\
                test.each([[[]]])('allocated twice', (value) => { expect(value === value).toBe(true) })\n\
                let later = 0\n\
                test.each([later])('reassigned', (value) => { expect(value).toBe(0) })\n\
                later = 1\n\
                test.for([{}])('inherited', ({ toString }) => { expect(toString).toBe(undefined) })\n\
                test.for([{ __proto__: base }])('prototype', ({ n }) => { expect(n).toBe(undefined) })";
    with_normalizer(main, &[], true, |normalizer, tree, found| {
        let keyed: Vec<_> = found
            .sites
            .iter()
            .map(|site| site_forms(normalizer, tree, site.node))
            .collect();
        assert_eq!(
            keyed[0][0], keyed[1][0],
            "the first row is the spelled test"
        );
        assert_ne!(keyed[0][1], keyed[1][0], "the second row is another");
        assert_eq!(keyed[2][0], keyed[3][0], "an object row binds by property");
        assert_eq!(
            keyed[4],
            [None],
            "a creating cell read twice is not written in"
        );
        assert_eq!(keyed[5], [None], "nor is an allocating one");
        assert_eq!(keyed[6], [None], "nor one reading a reassigned binding");
        assert_eq!(keyed[7], [None], "a key the row lacks may be inherited");
        assert_eq!(keyed[8], [None], "a row that sets its prototype");
        assert!(matches!(
            normalizer
                .modifiers(tree.child(found.sites[2].node, "callee").unwrap(), None)
                .rows
                .as_deref(),
            Some([TableRow {
                value: Row::Whole(_, Some(_)),
                ..
            }])
        ));
    })
}

/// A row cell stops describing a parameter after the callback writes that binding.
#[test]
fn written_row_parameters_are_never_substituted() {
    let main = "test.each([[6]])('simple', (x) => { x = 5; expect(x).toBe(6) })\n\
                test.each([[6]])('compound', (x) => { x += 1; expect(x).toBe(6) })\n\
                test.each([[6]])('update', (x) => { x++; expect(x).toBe(6) })\n\
                test.each([[6]])('destructure', (x) => { [x] = [5]; expect(x).toBe(6) })\n\
                test.each([[6]])('loop', (x) => { for (x of [5]) {} expect(x).toBe(6) })\n\
                test.each([[6]])('nested', (x) => { const write = () => { x = 5 }; write(); expect(x).toBe(6) })\n\
                test.for([{ x: 6 }])('object', ({ x }) => { x = 5; expect(x).toBe(6) })\n\
                test.each([[6]])('missing', (x, y) => { y = 5; expect(x).toBe(6) })\n\
                test.each([[6]])('shadow', (x) => { { let x = 0; x = 1; expect(x).toBe(1) } expect(x).toBe(6) })\n\
                test('shadow spelled', () => { { let x = 0; x = 1; expect(x).toBe(1) } expect(6).toBe(6) })\n\
                test.for([6])('whole extra', (x, y) => { y = 5; expect(x).toBe(6) })";
    with_normalizer(main, &[], true, |normalizer, tree, found| {
        let keyed: Vec<_> = found
            .sites
            .iter()
            .map(|site| site_forms(normalizer, tree, site.node))
            .collect();
        assert_eq!(keyed.len(), 11);
        assert!(
            keyed[..8].iter().all(|forms| forms == &[None]),
            "{keyed:#?}"
        );
        assert_eq!(
            keyed[8][0], keyed[9][0],
            "a write to a shadow must not refuse the row parameter"
        );
        assert!(
            keyed[10][0].is_some(),
            "a whole row does not propose a substitution for the extra parameter"
        );
    })
}

/// A body function declaration redeclares the parameter without writing it: every read sees the
/// function, so the row's cell does not describe the parameter.
#[test]
fn redeclared_row_parameters_are_never_substituted() {
    let main =
        "test.each([[6]])('redeclared', function (x) { function x() {} expect(x).toBe(6) })\n\
                test.each([[6]])('other name', function (x) { function y() {} expect(x).toBe(6) })";
    with_normalizer(main, &[], true, |normalizer, tree, found| {
        let keyed: Vec<_> = found
            .sites
            .iter()
            .map(|site| site_forms(normalizer, tree, site.node))
            .collect();
        assert_eq!(keyed.len(), 2, "{keyed:#?}");
        assert_eq!(keyed[0], [None], "{keyed:#?}");
        assert!(keyed[1][0].is_some(), "{keyed:#?}");
    })
}

/// `for` passes each row whole; outer elisions are skipped while spreads remain unreadable.
#[test]
fn whole_rows_are_never_spread_and_outer_holes_are_skipped() {
    let found = modifiers(
        "test.for([[1, 2]])('a', (row) => {})\n\
         test.each([[1], 2])('b', (row) => {})\n\
         test.each([, [1]])('c', (row) => {})\n\
         test.each([...rows])('d', (row) => {})",
    );
    let chains: Vec<_> = found.iter().map(|(chain, ..)| chain.clone()).collect();
    assert_eq!(chains[0], "api:test.for.(rows)");
    assert_eq!(chains[1], "api:test.each.(rows)");
    assert_eq!(chains[2], "api:test.each.(rows)");
    assert!(
        chains[3].starts_with("api:test.each.((ArrayExpression"),
        "{}",
        chains[3]
    );
}

/// Erasing a table wrapper does not admit spreads, dynamic tables or sparse callback inputs.
#[test]
fn wrapped_tables_keep_unreadable_input_boundaries() {
    with_normalizer(
        "test.each(([...[1, 1]]) as const)('spread', value => {})\n\
         test.each(([[, 1], [, 1]]) as const)('cells', value => {})\n\
         test.each((rows) as readonly number[])('dynamic', value => {})\n\
         test.each(([1, , 2]) as const)('literal', value => {})",
        &[],
        true,
        |normalizer, tree, found| {
            let rows: Vec<_> = found
                .sites
                .iter()
                .filter(|site| site.kind == SiteKind::Registers(crate::framework::Registers::Test))
                .map(|site| {
                    normalizer
                        .modifiers(tree.child(site.node, "callee").unwrap(), site.member)
                        .rows
                })
                .collect();
            assert_eq!(rows.len(), 4);
            assert!(rows[..3].iter().all(Option::is_none));
            let literal = rows[3].as_ref().unwrap();
            assert_eq!(
                literal.iter().map(|row| row.index).collect::<Vec<_>>(),
                [0, 2]
            );
        },
    );
}
