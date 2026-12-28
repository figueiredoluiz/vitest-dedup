use super::{Exports, Normalizer, Row, Setting, Structure, TableRow};
use crate::framework::vitest::DIALECT;
use crate::inventory::{inventory, Input, Inventory, Modules, SiteKind};
use crate::lang::{parse, NodeId, Tree};
use std::collections::HashMap;
use std::fs;

mod bindings;
mod deferred;
mod export_forms;
mod hook_restoration;
mod hook_visibility;
mod identity_order;
mod ownership;
mod registration;
mod scalar_rows;
mod scope_bounds;
mod syntax;
mod tables;

/// Runs `with` on a normalizer over `main` (written as `a.test.tsx`) in a project holding `files`,
/// with the tree and the inventory it was read with.
fn with_normalizer<T, F>(main: &str, files: &[(&str, &str)], globals: bool, with: F) -> T
where
    F: FnOnce(&mut Normalizer, &Tree, &Inventory) -> T,
{
    crate::testing::project(main, files, globals, |_, parsed, found, normalizer| {
        with(normalizer, &parsed.tree, found)
    })
}

/// The normal form of each test callback of `main`, by title, in a project holding `files`.
fn forms(main: &str, files: &[(&str, &str)]) -> HashMap<String, String> {
    with_normalizer(main, files, false, |normalizer, tree, inventory| {
        test_callbacks(tree, inventory)
            .map(|(title, callback)| (title, normalizer.of(callback)))
            .collect()
    })
}

/// Each test of `inventory` by title, with its callback (its last argument).
fn test_callbacks<'a>(
    tree: &'a Tree,
    inventory: &'a Inventory,
) -> impl Iterator<Item = (String, NodeId)> + 'a {
    inventory
        .sites
        .iter()
        .filter(|site| site.kind == SiteKind::Registers(crate::framework::Registers::Test))
        .map(|site| {
            let callback = tree
                .list(site.node, "arguments")
                .into_iter()
                .flatten()
                .last()
                .unwrap();
            (site.title.clone().unwrap(), callback)
        })
}

/// The forms of the test registered at `site`: one per table row (`None` for a row that cannot
/// bind), or its callback's alone when it has no table.
fn site_forms(normalizer: &mut Normalizer, tree: &Tree, site: NodeId) -> Vec<Option<String>> {
    let callee = tree.child(site, "callee").unwrap();
    let modifiers = normalizer.modifiers(callee, None);
    let callback = tree
        .list(site, "arguments")
        .into_iter()
        .flatten()
        .last()
        .unwrap();
    let parameters: Vec<_> = tree
        .list(callback, "params")
        .into_iter()
        .flatten()
        .collect();
    match modifiers.rows {
        None => vec![Some(normalizer.of(callback))],
        Some(rows) => rows
            .iter()
            .map(|row| {
                let (bound, every) = normalizer.bind_row(&parameters, &row.value)?;
                Some(normalizer.substituted(callback, bound, every))
            })
            .collect(),
    }
}

/// Runs `with` on a thread with half the stack a test thread gets, the budget a form is written in.
fn on_half_stack<T: Send + 'static>(with: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new()
        .stack_size(1024 * 1024)
        .spawn(with)
        .unwrap()
        .join()
        .unwrap()
}

/// Asserts the tests titled in `equal` share a normal form and those in `differ` do not.
fn check(main: &str, files: &[(&str, &str)], equal: &[(&str, &str)], differ: &[(&str, &str)]) {
    let forms = forms(main, files);
    let form = |title: &str| {
        forms
            .get(title)
            .unwrap_or_else(|| panic!("no test {title}"))
    };
    for (left, right) in equal {
        assert_eq!(
            form(left),
            form(right),
            "{left} and {right} should be equal"
        );
    }
    for (left, right) in differ {
        assert_ne!(form(left), form(right), "{left} and {right} should differ");
    }
}

const HEADER: &str = "import { test, expect } from 'vitest'\n";

/// Whether each test of `main` is order-dependent, by title.
fn order_dependent(main: &str) -> HashMap<String, bool> {
    with_normalizer(main, &[], false, |normalizer, tree, inventory| {
        test_callbacks(tree, inventory)
            .map(|(title, callback)| {
                (
                    title,
                    normalizer.order_dependent(tree.inner(callback), true),
                )
            })
            .collect()
    })
}

const ORDER_HEADER: &str =
    "import { test, describe, beforeEach, beforeAll, aroundEach, expect } from 'vitest'\n";
