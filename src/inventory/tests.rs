use super::{
    inventory, Input, Inventory, Label, Modules, Provenance, Reach, Setting, Site, SiteKind,
};
use crate::framework::vitest::DIALECT;
use crate::framework::{HookTiming, Registers};
use crate::lang::{parse, Lines};
use std::fs;
use std::path::Path;

mod array_slots;
mod assignments;
mod builder_receivers;
mod conditional_loads;
mod cycle_reach;
mod export_identity;
mod fixture_refusals;
mod forwarded_loads;
mod framework_exports;
mod hook_wrappers;
mod import_limits;
mod imported_reach;
mod imported_sequence;
mod mocks;
mod module_cache;
mod namespace_exports;
mod object_fields;
mod opaque_builders;
mod reach_refusals;
mod reach_scaling;
mod records;
mod registration_shapes;
mod returned_builders;
mod sequence_values;
mod site_identity;
mod stored_sequence;
mod wrapper_reach;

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

/// The kind and line of every wrapper call in `main`, in source order.
fn wrapper_calls(main: &str, files: &[(&str, &str)]) -> Vec<String> {
    sites(main, files, false)
        .into_iter()
        .filter(|site| site.contains("wrapper@"))
        .map(|site| site.split(':').next().unwrap().to_owned())
        .collect()
}
