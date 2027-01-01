//! Globals diagnostics and extraction agree on the resolved admitting-project decision.
use super::*;

/// A successful run retains an explicit-import control while root and admitting project disagree.
#[test]
fn globals_announcement_and_extraction_use_the_admitting_project_over_the_root() {
    for (root_globals, project_globals) in [(true, false), (false, true)] {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        std::fs::create_dir(root.join("src")).unwrap();
        std::fs::write(root.join("vitest.config.ts"), format!(
            "export default {{ test: {{ globals: {root_globals}, projects: [{{ test: {{ include: ['src/**/*.test.ts'], globals: {project_globals} }} }}] }} }}"
        )).unwrap();
        std::fs::write(
            root.join("src/ambient.test.ts"),
            "test('ambient control', () => { expect(7).toBe(7) })",
        )
        .unwrap();
        std::fs::write(root.join("src/imported.test.ts"), "import { test, expect } from 'vitest'; test('imported control', () => { expect(8).toBe(8) })").unwrap();
        let (code, stdout, stderr) =
            run_cli(root, &["--reporters", "jsonl", "--emit-test-fingerprints"]);
        assert_eq!(code, Some(0), "{stdout}\n{stderr}");
        let records = stdout
            .lines()
            .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
            .collect::<Vec<_>>();
        let tests = records_of(&records, "test");
        assert_eq!(
            tests.len(),
            if project_globals { 2 } else { 1 },
            "{records:#?}"
        );
        assert_eq!(records.last().unwrap()["type"], "summary");
        assert_eq!(records.last().unwrap()["testsAnalyzed"], tests.len());
        assert!(tests
            .iter()
            .any(|record| record["title"] == "imported control"));
        assert_eq!(
            tests
                .iter()
                .any(|record| record["title"] == "ambient control"),
            project_globals
        );
        assert_eq!(
            stderr.contains("sets `test.globals = true`"),
            project_globals,
            "{stderr}"
        );
    }
}
