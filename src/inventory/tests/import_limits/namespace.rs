//! Refusal and retained loads for namespace re-export graphs.

use super::*;
use crate::inventory::{CycleContext, CyclicExports, ModuleExports};
use std::collections::HashSet;

/// Namespace re-exports share the import depth limit and do not turn a neutral load into a site.
#[test]
fn namespace_reexport_loads_use_the_import_depth_limit() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut bytes = 0;
    for link in 0..MAX_DEPTH {
        let source = format!("export * as ns from './chain{}';", link + 1);
        bytes += source.len();
        fs::write(root.join(format!("chain{link}.ts")), source).unwrap();
    }
    fs::write(
        root.join(format!("chain{MAX_DEPTH}.ts")),
        "export const neutral = 1;",
    )
    .unwrap();
    let source = "import './chain0'; import { test } from 'vitest'; test('visible', () => {});";
    let mut modules = Modules::default();
    let far = read(root, source, &mut modules);
    assert_limit(
        &far,
        ImportLimit {
            kind: ImportLimitKind::Depth,
            module: PathBuf::from(format!("chain{MAX_DEPTH}.ts")),
            depth: MAX_DEPTH + 1,
            analyses: MAX_DEPTH,
            bytes,
        },
    );
    let near = source.replace("./chain0", &format!("./chain{}", MAX_DEPTH - 1));
    let near = read(root, &near, &mut modules);
    assert_eq!(near.sites.len(), 1);
    assert!(near.loads.is_empty());
    assert!(near.import_limit.is_none());

    assert_non_runtime_namespace_edges(root, source);
}

/// Type-only edges retain the ordinary test and make no hidden registration or load.
fn assert_non_runtime_namespace_edges(root: &Path, source: &str) {
    fs::write(
        root.join("type-bridge.ts"),
        "export { type ns } from './chain0';",
    )
    .unwrap();
    for (edge, expected) in [
        ("import { type ns } from './chain0'", 0),
        ("import { ns } from './chain0'", 0),
        ("import * as ns from './chain0'; type T = typeof ns", 0),
        ("import './type-bridge'", 1),
    ] {
        let mut modules = Modules::default();
        let source = source.replacen("import './chain0'", edge, 1);
        let found = read(root, &source, &mut modules);
        assert_eq!(found.sites.len(), 1, "{edge}");
        assert!(found.loads.is_empty(), "{edge}");
        assert!(
            found.import_limit.is_none(),
            "{edge}: {:?}",
            found.import_limit
        );
        assert_eq!(modules.work.analyses, expected, "{edge}");
    }
}

/// Entering a namespace cycle from either side preserves a proved load through a warm cache.
#[test]
fn namespace_reexport_loads_are_stable_across_cycle_entry_points() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(
        root.join("a.ts"),
        "export * as ns from './b'; import { test } from 'vitest'; test('loaded', () => {});",
    )
    .unwrap();
    fs::write(root.join("b.ts"), "export * as ns from './a';").unwrap();
    assert_warm_cycle_entries(root);
    let nested = "import './b';\n".repeat(MAX_IMPORT_ANALYSES + 1);
    fs::write(
        root.join("a.ts"),
        format!("{nested}import {{ test }} from 'vitest'; test('loaded', () => {{}});"),
    )
    .unwrap();
    let mut modules = Modules::default();
    let root_import = "import './a'; import { test } from 'vitest'; test('visible', () => {});";
    let found = read(root, root_import, &mut modules);
    assert!(found.import_limit.is_none(), "{:?}", found.import_limit);
    assert_eq!(found.sites.len(), 1);
    assert_eq!(found.loads.len(), 1);
    assert_eq!(modules.work.analyses, 2);
    assert_eq!(modules.work.retained_bytes, 0);

    assert_cycle_after_fanout(root, root_import);
}

/// Both initial entries preserve the load and its cached multiplicity.
fn assert_warm_cycle_entries(root: &Path) {
    for order in [["a", "b"], ["b", "a"]] {
        let mut modules = Modules::default();
        for entry in order {
            let source = format!(
                "import './{entry}'; import {{ test }} from 'vitest'; test('visible', () => {{}});"
            );
            let found = read(root, &source, &mut modules);
            assert_eq!(found.sites.len(), 1);
            assert_eq!(found.loads.len(), 1, "{order:?} through {entry}");
            assert!(found.import_limit.is_none());
            assert!(modules.active.is_empty());
        }
        let import = format!("import './{}';\n", order[0]);
        let source = format!(
            "{}import {{ test }} from 'vitest'; test('visible', () => {{}});",
            import.repeat(MAX_IMPORT_ANALYSES + 1)
        );
        let found = read(root, &source, &mut modules);
        assert!(found.import_limit.is_none(), "{:?}", found.import_limit);
        assert_eq!(found.sites.len(), 1);
        assert_eq!(found.loads.len(), MAX_IMPORT_ANALYSES + 1);
        assert_eq!(modules.work.analyses, 2);
        assert_eq!(modules.work.retained_bytes, 0);
    }
}

/// The same load survives a progressing analysis pass through both flat and nested graphs.
fn assert_cycle_after_fanout(root: &Path, root_import: &str) {
    let mut fanout = String::new();
    for n in 0..MAX_IMPORT_ANALYSES / 2 {
        fs::write(root.join(format!("x{n}.ts")), format!("import './y{n}';")).unwrap();
        fs::write(root.join(format!("y{n}.ts")), format!("import './x{n}';")).unwrap();
        fanout.push_str(&format!("import './x{n}';\n"));
    }
    fanout.push_str("import './a';\n");
    for nested in [false, true] {
        let source = if nested {
            fs::write(root.join("fanout.ts"), &fanout).unwrap();
            root_import.replace("./a", "./fanout")
        } else {
            format!("{fanout}import {{ test }} from 'vitest'; test('visible', () => {{}});")
        };
        let mut modules = Modules::default();
        let found = read(root, &source, &mut modules);
        assert!(
            found.import_limit.is_none(),
            "{nested}: {:?}",
            found.import_limit
        );
        assert_eq!(found.sites.len(), 1);
        assert_eq!(found.loads.len(), 1);
        assert_eq!(modules.work.prior_analyses, MAX_IMPORT_ANALYSES);
        assert_eq!(modules.work.retained_bytes, 0);
    }
}

/// Visit real project links under two live ancestors and vary the evidence for retaining them.
#[test]
fn cycle_ancestor_witness_uses_only_direct_cuts() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for file in ["left", "right", "neutral"] {
        fs::write(root.join(format!("{file}.ts")), "export const value = 1;").unwrap();
    }
    for (edge, required) in [
        ("import './right';", Some(2)),
        ("export * as fromRight from './right';", Some(2)),
        ("import type { value } from './neutral';", Some(1)),
        ("import './neutral';", None),
        ("import './missing';", None),
        ("import './leaf';", None),
    ] {
        let source = format!(
            "import './left'; {edge} import './left'; export {{ test as check }} from 'vitest';"
        );
        fs::write(root.join("leaf.ts"), source).unwrap();
        assert_cycle_ancestors(root, required, edge);
    }
}

/// A known export and the exact warm replay survive even when no cut-only witness exists.
fn assert_cycle_ancestors(root: &Path, required: Option<u32>, edge: &str) {
    let mut modules = Modules::default();
    let caller = root.join("root.test.ts");
    let left = modules.sources.resolve(&caller, "./left", root).unwrap();
    let right = modules.sources.resolve(&caller, "./right", root).unwrap();
    let leaf = modules.sources.resolve(&caller, "./leaf", root).unwrap();
    let setting = Setting {
        dialect: &crate::framework::vitest::DIALECT,
        globals: false,
        root,
        major: crate::framework::Formatting::Unknown,
    };
    modules.active.extend([left.clone(), right.clone()]);
    let cold = modules.exports(&leaf, setting, 3).unwrap();
    assert!(cold.names.contains_key("check"), "{edge}");
    let context = modules.cycle_context(&leaf);
    let cached = modules.work.cycle_exports.get(&context).unwrap();
    assert_eq!(
        cached
            .required_ancestors
            .map(|mask| mask.get().count_ones()),
        required,
        "{edge}"
    );
    let unrelated = root.join("unrelated.ts");
    let more = HashSet::from([left, right.clone(), unrelated]);
    assert_eq!(
        cached.direct_cuts_match(&context, &more),
        required.map(|_| true),
        "{edge}"
    );
    let missing = HashSet::from([right]);
    assert_eq!(
        cached.direct_cuts_match(&context, &missing),
        required.map(|_| false),
        "{edge}"
    );
    assert!(modules.cache.get(&setting.key(&leaf)).is_none());
    let before = (modules.work.analyses, modules.work.retained_bytes);
    let warm = modules.exports(&leaf, setting, 3).unwrap();
    assert_eq!(warm.names, cold.names, "{edge}");
    assert_eq!(warm.load_events.paths(), cold.load_events.paths(), "{edge}");
    assert_eq!(
        (modules.work.analyses, modules.work.retained_bytes),
        before,
        "{edge}"
    );
}

/// The inline witness replaces the spare-capacity field of the old ancestry vector.
#[test]
fn cycle_ancestor_witness_preserves_the_entry_cost() {
    type FormerEntry = ((Vec<PathBuf>, PathBuf), ModuleExports);
    assert_eq!(
        std::mem::size_of::<(CycleContext, CyclicExports)>(),
        std::mem::size_of::<FormerEntry>()
    );
}
