use super::*;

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
