//! Per-pass and aggregate import work across cold, warm, and retried reads.

use super::*;

/// A flat import root for measuring exact analysis-pass boundaries.
fn fanout(dir: &Path, modules: usize, content: &str) -> String {
    let mut source = String::new();
    for n in 0..modules {
        fs::write(dir.join(format!("m{n}.ts")), content).unwrap();
        source.push_str(&format!("import './m{n}';\n"));
    }
    source.push_str("import { test } from 'vitest'; test('visible', () => {});");
    source
}

/// Keep the first part of a generated import sequence and the visible registration.
fn import_prefix(source: &str, modules: usize) -> String {
    source
        .lines()
        .take(modules)
        .chain(std::iter::once(
            "import { test } from 'vitest'; test('visible', () => {});",
        ))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Count limits admit three progressing passes, reset per root, and preserve completed proofs.
#[test]
fn import_analysis_count_boundary_keeps_cached_proofs() {
    let dir = tempfile::tempdir().unwrap();
    let module = "export const value = 1;";
    let source = fanout(
        dir.path(),
        MAX_IMPORT_ANALYSES * MAX_IMPORT_ANALYSIS_PASSES + 1,
        module,
    );
    let mut modules = Modules::default();
    let exact_pass = import_prefix(&source, MAX_IMPORT_ANALYSES);
    let found = read(dir.path(), &exact_pass, &mut modules);
    assert_eq!(found.sites.len(), 1);
    assert!(found.import_limit.is_none());
    assert_eq!(modules.work.analyses, MAX_IMPORT_ANALYSES);

    let second_pass = import_prefix(&source, MAX_IMPORT_ANALYSES + 1);
    let found = read(dir.path(), &second_pass, &mut modules);
    assert_eq!(found.sites.len(), 1);
    assert!(found.import_limit.is_none());
    assert_eq!(modules.work.analyses, 1);

    let mut cold = Modules::default();
    let found = read(dir.path(), &second_pass, &mut cold);
    assert_eq!(found.sites.len(), 1);
    assert!(found.import_limit.is_none());
    assert_eq!(cold.work.prior_analyses, MAX_IMPORT_ANALYSES);
    assert_eq!(cold.work.analyses, 1);
    assert!(cold.active.is_empty());

    assert_aggregate_analysis_limit(dir.path(), &source, module.len());
}

/// Compare the exact aggregate budget with one more input and its warm-cache retry.
fn assert_aggregate_analysis_limit(root: &Path, source: &str, module_bytes: usize) {
    let max_analyses = MAX_IMPORT_ANALYSES * MAX_IMPORT_ANALYSIS_PASSES;
    let exact_total = import_prefix(source, max_analyses);
    let mut exact = Modules::default();
    let found = read(root, &exact_total, &mut exact);
    assert!(found.import_limit.is_none());
    assert_eq!(
        exact.work.prior_analyses + exact.work.analyses,
        max_analyses
    );

    let mut limited = Modules::default();
    let found = read(root, source, &mut limited);
    assert_eq!(found.sites.len(), 1);
    assert_limit(
        &found,
        ImportLimit {
            kind: ImportLimitKind::Analyses,
            module: PathBuf::from(format!("m{max_analyses}.ts")),
            depth: 1,
            analyses: max_analyses,
            bytes: max_analyses * module_bytes,
        },
    );
    assert_eq!(
        limited.work.prior_analyses,
        MAX_IMPORT_ANALYSES * (MAX_IMPORT_ANALYSIS_PASSES - 1)
    );
    assert_eq!(limited.work.analyses, MAX_IMPORT_ANALYSES);
    assert!(limited.active.is_empty());
    assert!(read(root, source, &mut limited).import_limit.is_none());
    assert_eq!(limited.work.analyses, 1);
}

/// A pass with any unreadable import cannot use its completed siblings to license a retry.
#[test]
fn import_analysis_retry_requires_only_reusable_progress() {
    let dir = tempfile::tempdir().unwrap();
    let valid = "export const value = 1;";
    let source = fanout(dir.path(), MAX_IMPORT_ANALYSES + 1, valid);
    fs::write(
        dir.path().join(format!("m{}.ts", MAX_IMPORT_ANALYSES - 1)),
        "export {",
    )
    .unwrap();
    let mut modules = Modules::default();
    let found = read(dir.path(), &source, &mut modules);
    assert_limit(
        &found,
        ImportLimit {
            kind: ImportLimitKind::Analyses,
            module: PathBuf::from(format!("m{MAX_IMPORT_ANALYSES}.ts")),
            depth: 1,
            analyses: MAX_IMPORT_ANALYSES,
            bytes: (MAX_IMPORT_ANALYSES - 1) * valid.len() + "export {".len(),
        },
    );
    assert_eq!(modules.work.prior_analyses, 0);
    assert!(!modules.work.retry_safe);
    assert!(crate::inventory::take_unread_imports());
}

/// Source work is admitted at the exact byte boundary and refused before parsing one more byte.
#[test]
fn import_source_byte_boundary_is_aggregate() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["a.ts", "b.ts"] {
        fs::write(
            dir.path().join(name),
            " ".repeat(MAX_IMPORT_SOURCE_BYTES / 2),
        )
        .unwrap();
    }
    fs::write(dir.path().join("c.ts"), " ").unwrap();
    let source =
        "import './a'; import './b'; import { test } from 'vitest'; test('visible', () => {});";
    let mut modules = Modules::default();
    let found = read(dir.path(), source, &mut modules);
    assert_eq!(found.sites.len(), 1);
    assert!(found.import_limit.is_none());
    assert_eq!(modules.work.bytes, MAX_IMPORT_SOURCE_BYTES);
    let mut cold = Modules::default();
    let found = read(dir.path(), &format!("{source} import './c';"), &mut cold);
    assert_eq!(found.sites.len(), 1);
    assert_limit(
        &found,
        ImportLimit {
            kind: ImportLimitKind::SourceBytes,
            module: PathBuf::from("c.ts"),
            depth: 1,
            analyses: 3,
            bytes: MAX_IMPORT_SOURCE_BYTES,
        },
    );
    assert_eq!(cold.work.bytes, MAX_IMPORT_SOURCE_BYTES);
    assert_eq!(cold.work.analyses, 3);
    assert!(cold.active.is_empty());
}

/// Retry passes share one source-byte budget rather than multiplying it.
#[test]
fn import_retry_does_not_reset_source_byte_work() {
    let dir = tempfile::tempdir().unwrap();
    let chunk = " ".repeat(MAX_IMPORT_SOURCE_BYTES / MAX_IMPORT_ANALYSES);
    let source = fanout(dir.path(), MAX_IMPORT_ANALYSES + 1, &chunk);
    fs::write(dir.path().join(format!("m{MAX_IMPORT_ANALYSES}.ts")), " ").unwrap();
    let mut modules = Modules::default();
    let found = read(dir.path(), &source, &mut modules);
    assert_limit(
        &found,
        ImportLimit {
            kind: ImportLimitKind::SourceBytes,
            module: PathBuf::from(format!("m{MAX_IMPORT_ANALYSES}.ts")),
            depth: 1,
            analyses: MAX_IMPORT_ANALYSES + 1,
            bytes: MAX_IMPORT_SOURCE_BYTES,
        },
    );
    assert_eq!(modules.work.prior_analyses, MAX_IMPORT_ANALYSES);
    assert_eq!(modules.work.analyses, 1);
}

/// Keep the cutoff when an already unreadable source is later reached past the depth bound.
#[test]
fn repeated_source_refusal_preserves_the_depth_bound() {
    let dir = tempfile::tempdir().unwrap();
    let unreadable = format!("export const value = '{}';", ":".repeat(40_000));
    fs::write(dir.path().join("large.ts"), &unreadable).unwrap();
    let mut bytes = unreadable.len();
    for index in 0..MAX_DEPTH {
        let target = if index + 1 == MAX_DEPTH {
            "large".to_owned()
        } else {
            format!("m{}", index + 1)
        };
        let source = format!("import './{target}';");
        bytes += source.len();
        fs::write(dir.path().join(format!("m{index}.ts")), source).unwrap();
    }
    let mut modules = Modules::default();
    let found = read(dir.path(), "import './large'; import './m0';", &mut modules);
    assert_limit(
        &found,
        ImportLimit {
            kind: ImportLimitKind::Depth,
            module: PathBuf::from("large.ts"),
            depth: MAX_DEPTH + 1,
            analyses: MAX_DEPTH + 1,
            bytes,
        },
    );
    assert!(crate::inventory::take_unread_imports());
}

/// A later root can observe the same file after its source is repaired.
#[test]
fn source_limit_refusal_does_not_hide_a_later_readable_export() {
    let dir = tempfile::tempdir().unwrap();
    let module = dir.path().join("helper.ts");
    let unreadable = format!("export const value = '{}';", ":".repeat(40_000));
    fs::write(&module, unreadable).unwrap();
    let source = "import { run } from './helper'; run('visible', () => {});";
    let mut modules = Modules::default();
    let refused = read(dir.path(), source, &mut modules);
    assert!(refused.sites.is_empty());
    assert!(refused.import_limit.is_none());
    assert!(crate::inventory::take_unread_imports());

    fs::write(&module, "export { test as run } from 'vitest';").unwrap();
    let recovered = read(dir.path(), source, &mut modules);
    assert_eq!(recovered.sites.len(), 1);
    assert!(recovered.import_limit.is_none());
    assert!(!crate::inventory::take_unread_imports());
}
