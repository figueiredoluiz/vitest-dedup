use super::*;

/// A root namespace export records the same direct helper load as the side-effect import.
#[test]
fn root_namespace_reexport_keeps_an_eager_load() {
    let eager = include_str!("../../../fixtures/oracle/root-namespace-load/eager.test.ts");
    let helper = include_str!("../../../fixtures/oracle/root-namespace-load/helper.ts");
    let files = [
        ("helper.ts", helper),
        (
            "barrel.ts",
            include_str!("../../../fixtures/oracle/root-namespace-load/barrel.ts"),
        ),
    ];
    for (source, sites, marker) in [
        (eager, 2, Some("export * as fixture")),
        (
            include_str!("../../../fixtures/oracle/root-namespace-load/type-only.test.ts"),
            1,
            None,
        ),
        (
            include_str!("../../../fixtures/oracle/root-namespace-load/side-effect.test.ts"),
            1,
            Some("import './helper'"),
        ),
        (
            include_str!("../../../fixtures/oracle/root-namespace-load/imported-barrel.test.ts"),
            1,
            Some("import './barrel'"),
        ),
    ] {
        assert_root_loads(source, &files, sites, marker.as_slice());
    }
}

/// Reuse existing import counts and withhold a new load when a root or producer is uncertain.
#[test]
fn root_namespace_load_requires_proved_collection() {
    let eager = include_str!("../../../fixtures/oracle/root-namespace-load/eager.test.ts");
    let helper = include_str!("../../../fixtures/oracle/root-namespace-load/helper.ts");
    let files = [("helper.ts", helper)];
    for (suffix, marker) in [
        ("import './helper'", Some("import './helper'")),
        (
            "export { type Marker } from './erased'",
            Some("export * as fixture"),
        ),
        (
            "export * as repeated from './helper'",
            Some("export * as fixture"),
        ),
        ("unknownCall()", None),
    ] {
        assert_root_loads(
            &format!("{eager}\n{suffix}\n"),
            &files,
            2,
            marker.as_slice(),
        );
    }
    assert_root_loads(
        eager,
        &[(
            "helper.ts",
            "import { test } from 'vitest'; export function register() { test('deferred', () => {}) }",
        )],
        2,
        &[],
    );
    assert_root_loads(
        eager,
        &[
            ("helper.ts", helper),
            (
                "vitest.config.ts",
                "export default { test: { isolate: false } }",
            ),
        ],
        2,
        &[],
    );
}

/// Count distinct eager producers in source order and reuse an import's count for the same file.
#[test]
fn root_namespace_load_with_side_effect_imports() {
    let mixed = include_str!("../../../fixtures/oracle/root-namespace-load/mixed.test.ts");
    let same = include_str!("../../../fixtures/oracle/root-namespace-load/same-producer.test.ts");
    let files = [
        (
            "helper.ts",
            include_str!("../../../fixtures/oracle/root-namespace-load/helper.ts"),
        ),
        (
            "additional.ts",
            include_str!("../../../fixtures/oracle/root-namespace-load/additional.ts"),
        ),
    ];
    assert_root_loads(same, &files, 1, &["import './helper.ts'"]);
    assert_root_loads(
        &format!("{mixed}\nimport './missing'\n"),
        &files,
        2,
        &["import './additional'"],
    );
    assert_root_loads(
        mixed,
        &files,
        2,
        &["export * as fixture", "import './additional'"],
    );
}

/// A root with a dynamic mock retains its import counts and refuses namespace loads.
#[test]
fn root_namespace_loads_withhold_on_dynamic_mock() {
    use crate::framework::{Dialect, Namespace};

    let dir = tempfile::tempdir().unwrap();
    let root = include_str!("../../../fixtures/oracle/root-namespace-load/mixed.test.ts");
    for (path, source) in [
        (
            "helper.ts",
            include_str!("../../../fixtures/oracle/root-namespace-load/helper.ts"),
        ),
        (
            "additional.ts",
            include_str!("../../../fixtures/oracle/root-namespace-load/additional.ts"),
        ),
    ] {
        fs::write(dir.path().join(path), source).unwrap();
    }
    let source = format!(
        "{root}\nimport {{ vi as tools }} from 'vitest';\ntest('mock', () => tools.doMock('./helper'));"
    );
    let path = dir.path().join("mixed.test.ts");
    let parsed = parse(&path, &source).unwrap();
    assert_eq!(parsed.parse_errors, 0);
    let import_offset = source.find("import './additional'").unwrap() as u32;
    // Let the mock binding pass the named-import proof to exercise the separate effect gate.
    let dialect_with_mock_import = Dialect {
        namespaces: &[
            Namespace {
                name: "expect",
                canonical: "expect",
                assertion: true,
            },
            Namespace {
                name: "vi",
                canonical: "vi",
                assertion: true,
            },
        ],
        ..DIALECT
    };
    for dialect in [&DIALECT, &dialect_with_mock_import] {
        let setting = Setting {
            root: dir.path(),
            dialect,
            globals: false,
            major: crate::framework::Formatting::Unknown,
        };
        let found = inventory(
            Input::new(&path, &source, &parsed, setting),
            &mut Modules::default(),
        );
        assert_eq!(found.sites.len(), 3);
        assert!(found.non_hoisted_mock);
        assert!(!found.conditional_provider_limit);
        assert_eq!(found.loads, [import_offset]);
    }
}

/// Count distinct conditional and eager producers through every admitted runtime link.
#[test]
fn root_namespace_loads_reconcile_producers_across_static_links() {
    let conditional =
        include_str!("../../../fixtures/oracle/root-namespace-load/conditional.test.ts");
    let mixed = include_str!("../../../fixtures/oracle/root-namespace-load/links.test.ts");
    let files = [
        (
            "conditional.ts",
            include_str!("../../../fixtures/oracle/root-namespace-load/conditional.ts"),
        ),
        (
            "conditional-peer.ts",
            include_str!("../../../fixtures/oracle/root-namespace-load/conditional-peer.ts"),
        ),
        (
            "helper.ts",
            include_str!("../../../fixtures/oracle/root-namespace-load/helper.ts"),
        ),
        (
            "additional.ts",
            include_str!("../../../fixtures/oracle/root-namespace-load/additional.ts"),
        ),
        (
            "barrel.ts",
            include_str!("../../../fixtures/oracle/root-namespace-load/barrel.ts"),
        ),
    ];
    assert_root_loads(
        conditional,
        &files,
        2,
        &[
            "export * as first",
            "export * as second",
            "import './helper'",
        ],
    );
    assert_root_loads(
        mixed,
        &files,
        1,
        &["import { marker }", "export * as relay", "export * from"],
    );
    for edge in [
        "export * as unproved from './missing'",
        "export * as raw from './helper?raw'",
    ] {
        assert_root_loads(
            &format!("{conditional}\n{edge}\n"),
            &files,
            2,
            &["import './helper'"],
        );
    }
}

/// Excess namespace fanout stops before resolution on both cold and warm paths.
#[test]
fn root_namespace_loads_bound_resolution_fanout() {
    use std::fmt::Write;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(
        root.join("helper.ts"),
        include_str!("../../../fixtures/oracle/root-namespace-load/helper.ts"),
    )
    .unwrap();
    let path = root.join("eager.test.ts");
    let setting = Setting {
        root,
        dialect: &DIALECT,
        globals: false,
        major: crate::framework::Formatting::Unknown,
    };
    let bound = super::super::MAX_TRACKED_PROVIDERS;
    let mut modules = Modules::default();
    for (edges, loads, lookups) in [(bound, 1, bound), (bound + 1, 0, 0)] {
        let mut source = "import { test } from 'vitest'\n".to_owned();
        for edge in 0..edges {
            writeln!(source, "export * as edge{edge} from './helper'").unwrap();
        }
        source.push_str("test('visible control', () => {})");
        let parsed = parse(&path, &source).unwrap();
        assert_eq!(parsed.parse_errors, 0);
        for _ in 0..2 {
            crate::lang::UNIQUE_RELATIVE_CHECKS.with(|count| count.set(0));
            let found = inventory(Input::new(&path, &source, &parsed, setting), &mut modules);
            assert_eq!(found.sites.len(), 1);
            assert_eq!(found.loads.len(), loads);
            assert!(found.import_limit.is_none());
            assert_eq!(
                crate::lang::UNIQUE_RELATIVE_CHECKS.with(|count| count.replace(0)),
                lookups,
            );
        }
    }
}

/// Preserve one directly loaded eager namespace when the combined producer set overflows.
#[test]
fn root_namespace_loads_keep_legacy_eager_offset_on_producer_overflow() {
    use std::fmt::Write;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join("entry.test.ts");
    let setting = Setting {
        root,
        dialect: &DIALECT,
        globals: false,
        major: crate::framework::Formatting::Unknown,
    };
    let helper = include_str!("../../../fixtures/oracle/root-namespace-load/helper.ts");
    let bound = super::super::MAX_TRACKED_PROVIDERS;
    let mut modules = Modules::default();
    for batch in (0..=bound)
        .collect::<Vec<_>>()
        .chunks(super::super::MAX_IMPORT_ANALYSES)
    {
        let mut warm = "import { test } from 'vitest'\n".to_owned();
        for index in batch {
            let helper_path = format!("helper{index}.ts");
            fs::write(root.join(&helper_path), helper).unwrap();
            writeln!(warm, "import './{helper_path}'").unwrap();
        }
        warm.push_str("test('warm control', () => {})");
        let parsed = parse(&path, &warm).unwrap();
        let found = inventory(Input::new(&path, &warm, &parsed, setting), &mut modules);
        assert_eq!(found.sites.len(), 1);
        assert_eq!(found.loads.len(), batch.len());
        assert!(found.import_limit.is_none());
    }
    for (imports, repeated_namespace, keep_namespace) in [
        (bound - 1, false, true),
        (bound, false, true),
        (bound + 1, false, false),
        (bound, true, false),
    ] {
        let mut source = "import { test } from 'vitest'\n".to_owned();
        let namespace_offset = source.len() as u32;
        writeln!(source, "export * as fixture from './helper{bound}.ts'").unwrap();
        if repeated_namespace {
            writeln!(source, "export * as repeated from './helper{bound}.ts'").unwrap();
        }
        let mut offsets = Vec::new();
        offsets.extend(keep_namespace.then_some(namespace_offset));
        for index in 0..imports {
            offsets.push(source.len() as u32);
            writeln!(source, "import './helper{index}.ts'").unwrap();
        }
        source.push_str("test('retained control', () => {})");
        let parsed = parse(&path, &source).unwrap();
        assert_eq!(parsed.parse_errors, 0);
        let found = inventory(Input::new(&path, &source, &parsed, setting), &mut modules);
        assert_eq!(found.sites.len(), 1);
        assert!(found.import_limit.is_none());
        assert_eq!(found.loads.len(), offsets.len(), "{imports} bare imports");
        assert_eq!(found.loads, offsets);
    }
}

/// A raw namespace export does not parse the underlying source as a module.
#[test]
fn root_raw_namespace_export_skips_the_source_lookup() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/oracle/root-namespace-load");
    let path = root.join("raw.test.ts");
    let source = include_str!("../../../fixtures/oracle/root-namespace-load/raw.test.ts");
    let parsed = parse(&path, source).unwrap();
    let setting = Setting {
        root: &root,
        dialect: &DIALECT,
        globals: false,
        major: crate::framework::Formatting::Unknown,
    };
    let mut modules = Modules::default();
    let found = inventory(Input::new(&path, source, &parsed, setting), &mut modules);
    assert_eq!(parsed.parse_errors, 0);
    assert_eq!(found.sites.len(), 1);
    assert!(found.loads.is_empty());
    assert!(!modules.work.source_view_read.get());
}

fn assert_root_loads(source: &str, files: &[(&str, &str)], sites: usize, markers: &[&str]) {
    let (found, parsed) = inventory_with_tree(source, files, false);
    assert_eq!(parsed.parse_errors, 0, "{source}");
    assert_eq!(found.sites.len(), sites, "{source}");
    assert!(!found.imports_limited, "{source}");
    let expected: Vec<_> = markers
        .iter()
        .map(|marker| source.find(marker).unwrap() as u32)
        .collect();
    assert_eq!(found.loads, expected, "{source}");
}

/// An invoked, stable local wrapper loads through a namespace barrel. Merely declaring it,
/// binding a generator, or replacing it with an inert function creates no load.
#[test]
fn eager_local_wrapper_loads_through_a_namespace_barrel() {
    let root = include_str!("../../../fixtures/oracle/eager-local-wrapper/eager.test.ts");
    let eager = include_str!("../../../fixtures/oracle/eager-local-wrapper/eager.ts");
    let barrel = include_str!("../../../fixtures/oracle/eager-local-wrapper/eager-barrel.ts");
    let deferred = include_str!("../../../fixtures/oracle/eager-local-wrapper/deferred.ts");
    let load_offset = root.find("import './eager-barrel'").unwrap() as u32;
    let observe = |helper: &str, loads: &[u32]| {
        let files = [("eager.ts", helper), ("eager-barrel.ts", barrel)];
        let (found, parsed) = inventory_with_tree(root, &files, false);
        assert_eq!(parsed.parse_errors, 0, "{helper}");
        assert_eq!(found.sites.len(), 2, "{helper}");
        assert!(!found.imports_limited, "{helper}");
        assert_eq!(found.loads, loads, "{helper}");
    };
    observe(eager, &[load_offset]);
    let declaration = eager.strip_suffix("\nregister()\n").unwrap();
    let hoisted = declaration.replace("function register", "register()\n\nfunction register");
    assert_ne!(hoisted, declaration);
    observe(&hoisted, &[load_offset]);
    let wrapped = eager.replace("\nregister()\n", "\n(register as typeof register)()\n");
    assert_ne!(wrapped, eager);
    observe(&wrapped, &[load_offset]);
    observe(deferred, &[]);
    for (anchor, changed) in [
        ("function register", "function* register"),
        ("\nregister()\n", "\nregister = () => {}\nregister()\n"),
        ("\nregister()\n", "\nif (false) register()\n"),
        (
            "\nregister()\n",
            "\nconst alias = register\nfunction registerOther() {}\nregisterOther()\n",
        ),
        ("\nregister()\n", "\nunknown()\nregister()\n"),
    ] {
        assert_eq!(eager.matches(anchor).count(), 1);
        let source = eager.replace(anchor, changed);
        observe(&source, &[]);
    }
}

/// A project namespace re-export transports the module's eager effect, while its member stays
/// unproved as a registration function.
#[test]
fn namespace_reexport_keeps_load_effect_without_forwarding_builder() {
    let mut files = [
        (
            "builder.ts",
            include_str!("../../../fixtures/oracle/stored-builder-forwarding-load/builder.ts"),
        ),
        (
            "helper.ts",
            include_str!("../../../fixtures/oracle/stored-builder-forwarding-load/helper.ts"),
        ),
        ("barrel.ts", "export * as fixture from './bridge'"),
        ("bridge.ts", ""),
        (
            "deferred.ts",
            "import { test } from 'vitest'; export const api = { run() { test('deferred', () => {}) } }",
        ),
        (
            "bridge.js",
            include_str!(
                "../../../fixtures/oracle/stored-builder-forwarding-load/namespace-js-bridge.js"
            ),
        ),
        (
            "decorated/bridge.ts",
            include_str!("../../../fixtures/oracle/stored-builder-forwarding-load/decorated/bridge.ts"),
        ),
        (
            "decorated/tsconfig.json",
            include_str!("../../../fixtures/oracle/stored-builder-forwarding-load/decorated/tsconfig.json"),
        ),
    ];
    let source = "import { test } from 'vitest'\n\
                  import { fixture } from './barrel'\n\
                  fixture.run('unproved member', () => {})\n\
                  test('retained', () => {})";
    assert_namespace_load_only_routes(source, &mut files);
    assert_retained_namespace_loads(source, &files);
    files[3].1 = "export * as nested from './helper'";
    let unused = "import { fixture } from './barrel'; import { test } from 'vitest'; test('retained', () => {});";
    let (found, _) = inventory_with_tree(unused, &files, false);
    assert!(found.loads.is_empty());
    assert_eq!(found.sites.len(), 1);
}

fn assert_retained_namespace_loads(source: &str, files: &[(&str, &str)]) {
    let mut retained = files.to_vec();
    retained.push((
        "tsconfig.json",
        include_str!(
            "../../../fixtures/oracle/stored-builder-forwarding-load/retained/tsconfig.json"
        ),
    ));
    for (bridge, loads) in [
        ("import { run } from './helper'", &[30][..]),
        ("import { type run } from './helper'", &[30][..]),
        ("export { type run } from './helper'", &[][..]),
        ("export type { run } from './helper'", &[][..]),
        ("import type { run } from './helper'", &[][..]),
    ] {
        retained[3].1 = bridge;
        let (found, parsed) = inventory_with_tree(source, &retained, false);
        assert_eq!(parsed.parse_errors, 0);
        assert_eq!(found.loads, loads, "{bridge}");
        assert_eq!(found.sites.len(), 1);
    }
}

fn assert_namespace_load_only_routes(source: &str, files: &mut [(&str, &str)]) {
    for (bridge, loads) in [
        ("export * as nested from './helper'", &[30][..]),
        ("export * as js from './bridge.js'", &[30][..]),
        ("export { run } from './helper'", &[30][..]),
        ("export * from './helper'", &[30][..]),
        ("import './helper'", &[30][..]),
        (
            "import { run } from './helper'; export const alias = run",
            &[30][..],
        ),
        (
            "import * as api from './helper'; export const alias = api.run",
            &[30][..],
        ),
        (
            "export * from './helper'; export { api } from './deferred'",
            &[30][..],
        ),
        ("import { type run } from './helper'", &[][..]),
        ("import { run } from './helper'", &[][..]),
        (
            "import { run } from './helper'; export type Signature = typeof run",
            &[][..],
        ),
        ("export { type run } from './helper'", &[][..]),
    ] {
        files[3].1 = bridge;
        let (found, parsed) = inventory_with_tree(source, files, false);
        assert_eq!(parsed.parse_errors, 0);
        assert_eq!(found.loads, loads, "{bridge}");
        assert_eq!(found.sites.len(), 1, "{bridge}");
        assert_eq!(found.sites[0].kind, SiteKind::Registers(Registers::Test));
        assert_eq!(found.sites[0].title.as_deref(), Some("retained"));
    }
}
