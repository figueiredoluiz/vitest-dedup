//! Corpus regression controls.
use super::*;

/// A hoisted dependency can supply the wrapper even when a nested package has a manifest.
#[test]
fn conditional_isolation_checks_hoisted_wrapper_declarations() {
    let root =
        include_str!("../../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let helper = include_str!("../../../fixtures/oracle/conditional-namespace-load/helper.ts");
    for (manifest, loads) in [
        (
            r#"{"name":"owned-workspace","private":true,"workspaces":["packages/*"],"devDependencies":{"vite":"npm:owned-wrapper@1.0.0"}}"#,
            0,
        ),
        (
            r#"{"name":"owned-workspace","private":true,"workspaces":["packages/*"],"devDependencies":{"vite":"^8.3.4"}}"#,
            1,
        ),
    ] {
        let path = "packages/member/conditional.test.ts";
        let files = [
            (path, root),
            (
                "packages/member/barrel.ts",
                "export * as helper from './helper';",
            ),
            ("packages/member/helper.ts", helper),
            (
                "packages/member/package.json",
                r#"{"name":"owned-member","type":"module"}"#,
            ),
            (
                "packages/member/vitest.config.ts",
                "import { defineConfig } from 'vite';\nexport default defineConfig({});",
            ),
            ("package.json", manifest),
        ];
        let directory = config_scope_fixture();
        let [corpus] = runs_at(directory.path(), "", &files, &[&[path]])
            .remove(0)
            .try_into()
            .unwrap();
        assert_conditional_namespace_corpus(path, corpus, loads);
        let [narrow] = runs_at(
            directory.path(),
            "packages/member",
            &files,
            &[&["conditional.test.ts"]],
        )
        .remove(0)
        .try_into()
        .unwrap();
        assert_conditional_namespace_corpus("conditional.test.ts", narrow, 0);
    }
}

/// Wrapper links stay in a governing dependency directory within the selected analysis root.
#[test]
#[cfg_attr(windows, ignore = "requires permission to create directory symlinks")]
fn conditional_isolation_confines_installed_wrapper_links() {
    const STOCK: &[u8] = br#"{"name":"vite","type":"module","exports":"./index.js"}"#;
    const REPLACEMENT: &[u8] =
        br#"{"name":"other-wrapper","type":"module","exports":"./index.js"}"#;
    let store = "node_modules/.pnpm/vite@8.3.4/node_modules/vite";
    for (package_dir, link_manifest, manifest, workspace_loads, member_loads) in [
        ("packages/vite", false, STOCK, 0, 0),
        ("packages/app/node_modules/.store/vite", false, STOCK, 1, 1),
        (store, false, STOCK, 1, 0),
        (store, false, REPLACEMENT, 0, 0),
        (store, false, b"{}", 0, 0),
        (store, false, b"{", 0, 0),
        (store, false, b"\xff", 0, 0),
        ("packages/other/node_modules/vite", false, STOCK, 0, 0),
        ("packages/vite", true, STOCK, 0, 0),
    ] {
        let directory = config_scope_fixture_with(|root| {
            prepare_linked_wrapper(root, package_dir, link_manifest, manifest)
        });
        let root = directory.path();
        let member = root.join("packages/app");
        let path = member.join("conditional.test.ts");
        let source = fs::read_to_string(&path).unwrap();
        for (scope, relative, loads) in [
            (root, "packages/app/conditional.test.ts", workspace_loads),
            (member.as_path(), "conditional.test.ts", member_loads),
        ] {
            let corpus =
                file(&path, &source, Setting::vitest5(scope), &mut Run::default()).unwrap();
            assert_conditional_namespace_corpus(relative, corpus, loads);
        }
    }
}

/// Ancestor metadata can withhold isolation without rejecting an otherwise readable baseline.
#[test]
fn conditional_isolation_probes_ancestor_manifest_without_rejecting_baseline() {
    let limit = crate::framework::vitest::config::MAX_CONFIG_SOURCE_BYTES as usize;
    let large = vec![b' '; limit + 1];
    for (manifest, loads) in [
        (br#"{"devDependencies":{"vite":"^8.3.4"}}"#.as_slice(), 1),
        (
            br#"{"devDependencies":{"vite":"npm:other-wrapper@1.0.0"}}"#.as_slice(),
            0,
        ),
        (b"\xff", 0),
        (b"{", 0),
        (large.as_slice(), 0),
    ] {
        assert_ancestor_wrapper_manifest(manifest, loads);
    }
}

/// Vitest loads the first configuration a directory holds in its own order, `vitest.config`
/// before `vite.config`, so the one it passes over is not read for isolation.
#[test]
fn shadowed_configuration_is_not_read_for_isolation() {
    for (configs, loads) in [
        // The Vitest configuration governs; the Vite one beside it is never loaded.
        (
            vec![
                ("vitest.config.ts", "export default {}"),
                (
                    "vite.config.ts",
                    "export default { plugins: [react()], test: {} }",
                ),
            ],
            1,
        ),
        (
            vec![
                (
                    "vitest.config.ts",
                    "export default { test: { isolate: false } }",
                ),
                ("vite.config.ts", "export default {}"),
            ],
            0,
        ),
        // Without a Vitest configuration the Vite one is the configuration.
        (vec![("vite.config.ts", "export default {}")], 1),
        (
            vec![(
                "vite.config.ts",
                "export default { plugins: [react()], test: {} }",
            )],
            0,
        ),
        // The same order holds among one name's extensions.
        (
            vec![
                ("vitest.config.ts", "export default {}"),
                (
                    "vitest.config.mts",
                    "export default { test: { isolate: false } }",
                ),
            ],
            1,
        ),
    ] {
        assert_shadowed_configurations(configs, loads);
    }
}

/// Both source authorities preserve ancestor manifest refusal and the ordinary baseline.
fn assert_ancestor_wrapper_manifest(manifest: &[u8], loads: usize) {
    let source =
        include_str!("../../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let config = include_bytes!(
        "../../../tests/fixtures/conditional-namespace-load/linked-wrapper-config.ts"
    );
    let relative = "packages/app/conditional.test.ts";
    let directory = crate::modes::tests::repository_with(&[
        ("package.json", manifest),
        ("packages/app/package.json", b"{}"),
        ("packages/app/vitest.config.ts", config),
        (relative, source.as_bytes()),
        (
            "packages/app/barrel.ts",
            include_bytes!("../../../fixtures/oracle/conditional-namespace-load/barrel.ts"),
        ),
        (
            "packages/app/helper.ts",
            include_bytes!("../../../fixtures/oracle/conditional-namespace-load/helper.ts"),
        ),
    ]);
    let root = directory.path().canonicalize().unwrap();
    let view = std::sync::Arc::new(crate::modes::RevisionFiles::load(&root, "HEAD", None).unwrap());
    for sources in [
        crate::lang::Sources::default(),
        crate::lang::Sources::committed(view.clone()),
    ] {
        let corpus = file(
            &root.join(relative),
            source,
            Setting::vitest5(&root),
            &mut Run::with_sources(sources),
        )
        .unwrap();
        assert_conditional_namespace_corpus(relative, corpus, loads);
    }
    assert!(
        view.ensure_readable().is_ok(),
        "ancestor metadata rejected the baseline"
    );
}

/// Verify shadowed configurations.
fn assert_shadowed_configurations(configs: Vec<(&str, &str)>, loads: usize) {
    let root =
        include_str!("../../../fixtures/oracle/conditional-namespace-load/conditional.test.ts");
    let helper = include_str!("../../../fixtures/oracle/conditional-namespace-load/helper.ts");
    let barrel = include_str!("../../../fixtures/oracle/conditional-namespace-load/barrel.ts");
    let mut files = vec![
        ("conditional.test.ts", root),
        ("barrel.ts", barrel),
        ("helper.ts", helper),
    ];
    files.extend(configs);
    assert_owned_conditional_namespace_route(&files, loads);
}
