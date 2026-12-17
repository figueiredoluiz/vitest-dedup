//! Working-tree configuration diagnostics.

use super::*;

/// Missing inheritance targets and malformed configs produce distinct gaps.
#[test]
fn tsconfig_failures_are_classified_as_absent_or_unreadable() {
    // Unique per-project directories: the gap registry is process-wide and `cargo test`
    // runs tests in parallel, so one test's tsconfig must never be another's.
    let dir = tempfile::tempdir().unwrap();
    let absent = dir.path().join("absent");
    let unreadable = dir.path().join("unreadable");
    std::fs::create_dir_all(absent.clone()).unwrap();
    std::fs::create_dir_all(unreadable.join("generated")).unwrap();
    std::fs::write(
        absent.join("tsconfig.json"),
        "{ \"extends\": \"./generated/tsconfig.json\" }",
    )
    .unwrap();
    std::fs::write(
        unreadable.join("tsconfig.json"),
        "{ \"extends\": \"./generated/tsconfig.json\" }",
    )
    .unwrap();
    std::fs::write(unreadable.join("generated/tsconfig.json"), "not json").unwrap();
    let absent_test = absent.join("a.test.ts");
    let unreadable_test = unreadable.join("b.test.ts");
    std::fs::write(&absent_test, "import { x } from '~/y';\n").unwrap();
    std::fs::write(&unreadable_test, "import { x } from '~/y';\n").unwrap();

    assert!(resolve_file(&absent_test, "~/y", &absent).is_none());
    assert!(resolve_file(&unreadable_test, "~/y", &unreadable).is_none());
    let gaps = take_tsconfig_gaps();
    let absent_gap = gaps
        .iter()
        .filter(|(gap, _)| matches!(gap, TsconfigGap::Absent(path) if path.starts_with(&absent)))
        .map(|(_, count)| count)
        .sum::<usize>();
    let unreadable_gap = gaps
        .iter()
        .filter(|(gap, _)| matches!(gap, TsconfigGap::Unreadable(path) if path.starts_with(&unreadable)))
        .map(|(_, count)| count)
        .sum::<usize>();
    assert!(
        absent_gap >= 1,
        "the missing target is an absent gap: {gaps:?}"
    );
    assert!(
        unreadable_gap >= 1,
        "the unreadable file is an unreadable gap: {gaps:?}"
    );
}
