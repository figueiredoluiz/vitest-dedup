//! Corpus regression controls.
use super::*;

/// A forwarding helper's eager call counts once, including through a namespace re-export.
#[test]
fn forwarding_builder_load_keeps_owned_ordinary_duplicate() {
    let mut found = corpora(
        BUILDER_INPUTS,
        &[
            "load.test.ts",
            "forward.test.ts",
            "pure.test.ts",
            "namespace-load.test.ts",
            "namespace-controls.test.ts",
            "initializer.test.ts",
            "exported-initializer.test.ts",
        ],
    );
    assert_eq!(found.len(), 7);
    assert_direct_builder_load(found.remove(0));
    let forward = found.remove(0);
    assert_eq!(forward.tests.len(), 2, "{forward:?}");
    assert_eq!(
        forward.exclusions().get(&Exclusion::RegisteredElsewhere),
        Some(&2)
    );
    assert_eq!(
        forward
            .sites
            .iter()
            .map(|site| (site.kind, site.line))
            .collect::<Vec<_>>(),
        [("module-load", 2), ("wrapper", 3)]
    );

    let pure = found.remove(0);
    assert_eq!(pure.tests.len(), 1, "{pure:?}");
    assert!(pure.exclusions().is_empty());
    assert!(pure.sites.iter().all(|site| site.kind != "module-load"));

    assert_namespace_builder_load(found.remove(0));
    assert_builder_controls(found);
}

/// Owned files for eager and stored builder load controls.
const BUILDER_INPUTS: &[(&str, &str)] = & [
        (
            "builder.ts",
            include_str!("../../../fixtures/oracle/stored-builder-forwarding-load/builder.ts"),
        ),
        (
            "helper.ts",
            include_str!("../../../fixtures/oracle/stored-builder-forwarding-load/helper.ts"),
        ),
        (
            "pure-helper.ts",
            include_str!("../../../fixtures/oracle/stored-builder-forwarding-load/pure-helper.ts"),
        ),
        (
            "load.test.ts",
            include_str!("../../../fixtures/oracle/stored-builder-forwarding-load/load.test.ts"),
        ),
        (
            "forward.test.ts",
            include_str!("../../../fixtures/oracle/stored-builder-forwarding-load/forward.test.ts"),
        ),
        (
            "pure.test.ts",
            include_str!("../../../fixtures/oracle/stored-builder-forwarding-load/pure.test.ts"),
        ),
        (
            "namespace-barrel.ts",
            include_str!("../../../fixtures/oracle/stored-builder-forwarding-load/namespace-barrel.ts"),
        ),
        (
            "namespace-bridge.ts",
            include_str!("../../../fixtures/oracle/stored-builder-forwarding-load/namespace-bridge.ts"),
        ),
        (
            "classic/bridge.tsx",
            include_str!("../../../fixtures/oracle/stored-builder-forwarding-load/classic/bridge.tsx"),
        ),
        (
            "classic/tsconfig.json",
            include_str!("../../../fixtures/oracle/stored-builder-forwarding-load/classic/tsconfig.json"),
        ),
        (
            "automatic/bridge.tsx",
            include_str!("../../../fixtures/oracle/stored-builder-forwarding-load/automatic/bridge.tsx"),
        ),
        (
            "automatic/tsconfig.json",
            include_str!("../../../fixtures/oracle/stored-builder-forwarding-load/automatic/tsconfig.json"),
        ),
        (
            "retained/bridge.ts",
            include_str!(
                "../../../fixtures/oracle/stored-builder-forwarding-load/retained/bridge.ts"
            ),
        ),
        (
            "retained/type-forwarder.ts",
            include_str!(
                "../../../fixtures/oracle/stored-builder-forwarding-load/retained/type-forwarder.ts"
            ),
        ),
        (
            "retained/tsconfig.json",
            include_str!(
                "../../../fixtures/oracle/stored-builder-forwarding-load/retained/tsconfig.json"
            ),
        ),
        (
            "namespace-elided-barrel.ts",
            include_str!(
                "../../../fixtures/oracle/stored-builder-forwarding-load/namespace-elided-barrel.ts"
            ),
        ),
        (
            "namespace-erased-type-barrel.ts",
            include_str!(
                "../../../fixtures/oracle/stored-builder-forwarding-load/namespace-erased-type-barrel.ts"
            ),
        ),
        (
            "namespace-js-bridge.js",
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
        (
            "namespace-pure-barrel.ts",
            include_str!(
                "../../../fixtures/oracle/stored-builder-forwarding-load/namespace-pure-barrel.ts"
            ),
        ),
        (
            "namespace-type-barrel.ts",
            include_str!(
                "../../../fixtures/oracle/stored-builder-forwarding-load/namespace-type-barrel.ts"
            ),
        ),
        (
            "namespace-load.test.ts",
            include_str!(
                "../../../fixtures/oracle/stored-builder-forwarding-load/namespace-load.test.ts"
            ),
        ),
        (
            "namespace-controls.test.ts",
            include_str!(
                "../../../fixtures/oracle/stored-builder-forwarding-load/namespace-controls.test.ts"
            ),
        ),
        (
            "initializing-helper.ts",
            include_str!(
                "../../../fixtures/oracle/stored-builder-forwarding-load/initializing-helper.ts"
            ),
        ),
        (
            "initializer.test.ts",
            include_str!("../../../fixtures/oracle/stored-builder-forwarding-load/initializer.test.ts"),
        ),
        (
            "exported-initializer-helper.ts",
            include_str!(
                "../../../fixtures/oracle/stored-builder-forwarding-load/exported-initializer-helper.ts"
            ),
        ),
        (
            "exported-initializer.test.ts",
            include_str!(
                "../../../fixtures/oracle/stored-builder-forwarding-load/exported-initializer.test.ts"
            ),
        ),
    ];

/// Verify direct builder load.
fn assert_direct_builder_load(load: FileCorpus) {
    assert_eq!(load.tests.len(), 3, "{load:?}");
    assert_eq!(
        load.exclusions().get(&Exclusion::RegisteredElsewhere),
        Some(&1)
    );
    assert!(load
        .sites
        .iter()
        .any(|site| site.kind == "module-load" && site.line == 2));
    let findings = owned_findings("load.test.ts", load).findings;
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(findings[0].rule, crate::model::Rule::DuplicateTest);
    assert_eq!(findings[0].titles, ["retained left", "retained right"]);
}

/// Verify namespace builder load.
fn assert_namespace_builder_load(namespace: FileCorpus) {
    assert_eq!(namespace.tests.len(), 3, "{namespace:?}");
    assert_eq!(
        namespace.exclusions().get(&Exclusion::RegisteredElsewhere),
        Some(&1)
    );
    assert_eq!(
        namespace
            .sites
            .iter()
            .map(|site| (site.kind, site.line))
            .collect::<Vec<_>>(),
        [("module-load", 2), ("test", 3), ("test", 4)]
    );
    let findings = owned_findings("namespace-load.test.ts", namespace).findings;
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(findings[0].rule, crate::model::Rule::DuplicateTest);
    assert_eq!(
        findings[0].titles,
        ["namespace retained left", "namespace retained right"]
    );
}

/// Preserve the pure namespace and initialization controls after eager loads are consumed.
fn assert_builder_controls(mut found: Vec<FileCorpus>) {
    let controls = found.remove(0);
    assert_eq!(controls.tests.len(), 1, "{controls:?}");
    assert!(controls.exclusions().is_empty());
    assert_eq!(
        controls
            .sites
            .iter()
            .map(|site| (site.kind, site.line))
            .collect::<Vec<_>>(),
        [("test", 8)]
    );

    for case in found {
        assert_eq!(case.tests.len(), 2, "{case:?}");
        assert_eq!(
            case.exclusions().get(&Exclusion::RegisteredElsewhere),
            Some(&1)
        );
        assert_eq!(
            case.sites
                .iter()
                .map(|site| (site.kind, site.line))
                .collect::<Vec<_>>(),
            [("module-load", 2), ("test", 3)]
        );
    }
}
