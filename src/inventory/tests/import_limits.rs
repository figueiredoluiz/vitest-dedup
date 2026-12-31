use super::*;
use crate::inventory::{
    take_unread_imports, ImportLimit, ImportLimitKind, MAX_DEPTH, MAX_IMPORT_ANALYSES,
    MAX_IMPORT_ANALYSIS_PASSES, MAX_IMPORT_SOURCE_BYTES,
};
use std::path::PathBuf;

mod namespace;
mod passes;

/// A retained parse belongs to an exact path and source and is discarded when the pass ends.
#[test]
fn retained_import_syntax_uses_current_source() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(
        root.join("catalog.ts"),
        format!("export const entries = '{}';", ":".repeat(40_000)),
    )
    .unwrap();
    let source = "import './catalog'; export { test as first } from 'vitest';";
    let shared = root.join("shared.ts");
    let other = root.join("other.ts");
    fs::write(&shared, source).unwrap();
    fs::write(&other, source).unwrap();
    let setting = Setting {
        dialect: &DIALECT,
        globals: false,
        root,
        major: crate::framework::Formatting::Unknown,
    };
    let mut modules = Modules::default();
    for path in [&shared, &other] {
        assert!(modules
            .exports(path, setting, 1)
            .unwrap()
            .names
            .contains_key("first"));
        assert!(take_unread_imports());
    }
    assert_eq!(modules.work.parsed_imports.len(), 2);
    fs::write(&shared, source.replace("first", "later")).unwrap();
    let exports = modules.exports(&shared, setting, 1).unwrap();
    assert!(exports.names.contains_key("later"));
    assert!(!exports.names.contains_key("first"));
    assert!(take_unread_imports());
    let _ = read(root, "import './shared';", &mut modules);
    assert!(take_unread_imports());
    assert!(modules.work.parsed_imports.is_empty());
    assert_eq!(modules.work.retained_bytes, 0);
}

/// A retained export result stops replaying when its child no longer resolves.
#[test]
fn retained_import_exports_recheck_the_dependency() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let original = root.join("catalog.ts");
    fs::write(
        &original,
        format!("export const entries = '{}';", ":".repeat(40_000)),
    )
    .unwrap();
    let shared = root.join("shared.ts");
    fs::write(&shared, "export { check } from './catalog';").unwrap();
    let setting = Setting {
        dialect: &DIALECT,
        globals: false,
        root,
        major: crate::framework::Formatting::Unknown,
    };
    let mut modules = Modules::default();
    assert!(modules
        .exports(&shared, setting, 1)
        .unwrap()
        .names
        .is_empty());
    assert!(take_unread_imports());
    assert!(modules
        .exports(&shared, setting, 1)
        .unwrap()
        .names
        .is_empty());
    assert!(take_unread_imports());
    assert_eq!(modules.work.analyses, 2);
    fs::remove_file(original).unwrap();
    assert!(modules
        .exports(&shared, setting, 1)
        .unwrap()
        .names
        .is_empty());
    assert!(!take_unread_imports());
    assert_eq!(modules.work.analyses, 3);
    assert_eq!(modules.work.replay_checks, 2);
}

/// Assert the first refusal and every counter that explains it.
fn assert_limit(found: &Inventory, expected: ImportLimit) {
    assert!(found.imports_limited);
    assert_eq!(found.import_limit.as_ref(), Some(&expected));
    let ImportLimit {
        kind,
        module,
        depth,
        analyses,
        bytes,
    } = &expected;
    let module = module.display();
    let bound = match kind {
        ImportLimitKind::Depth => "depth",
        ImportLimitKind::Analyses => "module-analysis count",
        ImportLimitKind::SourceBytes => "source-byte work",
        ImportLimitKind::LinkedSummaryBytes => "linked-summary byte",
    };
    assert_eq!(
        expected.detail(),
        format!(
            "import analysis reached its {bound} limit at {module} (depth {depth}, {analyses} analyses, {bytes} source bytes), so imported effects and registrations are unknown"
        )
    );
}

/// Copy the permanent runtime/corpus case into an isolated project.
fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/recall/import-depth-cut");
    for entry in fs::read_dir(fixture).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_file() {
            fs::copy(entry.path(), dir.path().join(entry.file_name())).unwrap();
        }
    }
    dir
}

/// Read a root using the same persistent cache that later test files will see.
fn read(dir: &Path, source: &str, modules: &mut Modules) -> Inventory {
    let path = dir.join("root.test.ts");
    fs::write(&path, source).unwrap();
    let parsed = parse(&path, source).unwrap();
    inventory(
        Input::new(
            &path,
            source,
            &parsed,
            Setting {
                dialect: &DIALECT,
                globals: false,
                root: dir,
                major: crate::framework::Formatting::Unknown,
            },
        ),
        modules,
    )
}

/// A depth refusal stops duplicate-import amplification without poisoning shallower proofs.
#[test]
fn owned_import_cut_stops_work_and_recovers_from_nearer_root() {
    let dir = project();
    let source = fs::read_to_string(dir.path().join("deep.test.ts")).unwrap();
    let control = fs::read_to_string(dir.path().join("control.test.ts")).unwrap();
    let mut modules = Modules::default();
    for _ in 0..2 {
        let found = read(dir.path(), &source, &mut modules);
        assert_eq!(found.sites.len(), 2);
        assert_limit(
            &found,
            ImportLimit {
                kind: ImportLimitKind::Depth,
                module: PathBuf::from(format!("m{MAX_DEPTH}.ts")),
                depth: MAX_DEPTH + 1,
                analyses: MAX_DEPTH,
                bytes: modules.work.bytes,
            },
        );
        assert_eq!(modules.work.analyses, MAX_DEPTH);
        assert!(modules.active.is_empty());
        for depth in 0..MAX_DEPTH {
            assert!(modules
                .cache
                .get(&(
                    dir.path().join(format!("m{depth}.ts")),
                    (false, crate::framework::Formatting::Unknown),
                ))
                .is_none());
        }
        let found = read(dir.path(), &control, &mut modules);
        assert_eq!(found.sites.len(), 2);
        assert!(!found.imports_limited);
        assert!(found.import_limit.is_none());
        assert_eq!(modules.work.analyses, 0);
    }
    let near = source.replace("'./m0'", "'./m1'");
    let found = read(dir.path(), &near, &mut modules);
    assert_eq!((found.sites.len(), found.loads.len()), (2, 1));
    assert!(found.import_limit.is_none());
    assert_eq!(modules.work.analyses, MAX_DEPTH);
    // Completed cache entries are evidence even when reused from a farther root.
    let found = read(dir.path(), &source, &mut modules);
    assert_eq!((found.sites.len(), found.loads.len()), (2, 1));
    assert!(found.import_limit.is_none());
    assert_eq!(modules.work.analyses, 1);
}

/// Re-export routes share the same stop, while erased imports do not spend import work.
#[test]
fn import_limits_cover_reexports_but_not_erased_imports() {
    let dir = project();
    let source = fs::read_to_string(dir.path().join("deep.test.ts")).unwrap();
    for prefix in ["export * from", "export { value } from"] {
        for depth in 0..MAX_DEPTH {
            fs::write(
                dir.path().join(format!("m{depth}.ts")),
                format!("{prefix} './m{}';\nimport './m{}';\n", depth + 1, depth + 1),
            )
            .unwrap();
        }
        let leaf = dir.path().join(format!("m{MAX_DEPTH}.ts"));
        fs::write(&leaf, "export const value = 1;").unwrap();
        let mut modules = Modules::default();
        let found = read(dir.path(), &source, &mut modules);
        assert_eq!(found.sites.len(), 2);
        assert_eq!(
            found.import_limit.as_ref().map(|limit| limit.kind),
            Some(ImportLimitKind::Depth)
        );
        assert_eq!(modules.work.analyses, MAX_DEPTH);
    }
    let erased = source.replace("import './m0'", "import type { value } from './m0'");
    let mut modules = Modules::default();
    let found = read(dir.path(), &erased, &mut modules);
    assert_eq!(found.sites.len(), 2);
    assert!(found.import_limit.is_none());
    assert_eq!(modules.work.analyses, 0);
}

/// A cycle consumes no additional analysis attempt and does not itself trigger a new refusal.
#[test]
fn import_cycle_retains_existing_within_bound_handling() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a.ts"), "import './b';").unwrap();
    fs::write(dir.path().join("b.ts"), "import './a';").unwrap();
    let source = "import './a'; import { test } from 'vitest'; test('visible', () => {});";
    let mut modules = Modules::default();
    let found = read(dir.path(), source, &mut modules);
    assert_eq!(found.sites.len(), 1);
    assert!(found.import_limit.is_none());
    assert_eq!(modules.work.analyses, 2);
    assert!(modules.active.is_empty());
}

/// Local and exported runner readers consume the recorded import refusal before making a plan.
#[test]
fn runner_plans_refuse_an_incomplete_import_inventory() {
    use crate::inventory::runners::{self, Refusal};
    let dir = project();
    fs::write(
        dir.path().join(format!("m{MAX_DEPTH}.ts")),
        "export const value = 1;",
    )
    .unwrap();
    let source = "import './m0'; import { test } from 'vitest'; export function run() { test('held', () => {}); }";
    let path = dir.path().join("root.test.ts");
    let mut modules = Modules::default();
    let found = read(dir.path(), source, &mut modules);
    assert_eq!(found.sites.len(), 1);
    assert_eq!(
        found.import_limit.as_ref().map(|limit| limit.kind),
        Some(ImportLimitKind::Depth)
    );
    let parsed = parse(&path, source).unwrap();
    let callee = parsed
        .tree
        .nodes()
        .find(|&node| {
            parsed.tree.kind(node) == "Identifier" && parsed.tree.text(node, "name") == Some("run")
        })
        .unwrap();
    assert!(matches!(
        runners::local(&parsed, &found, callee),
        Err(Refusal::Limit)
    ));
    let setting = Setting {
        dialect: &DIALECT,
        globals: false,
        root: dir.path(),
        major: crate::framework::Formatting::Unknown,
    };
    assert!(matches!(
        runners::template(&crate::lang::Sources::default(), &path, "run", setting),
        Err(Refusal::Limit)
    ));
    fs::write(&path, source.replace("'./m0'", "'./m1'")).unwrap();
    let plan = runners::template(&crate::lang::Sources::default(), &path, "run", setting).unwrap();
    assert_eq!(plan.steps.len(), 1);
}
