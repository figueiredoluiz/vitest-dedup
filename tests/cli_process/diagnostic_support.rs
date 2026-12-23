//! diagnostic support for the process-level CLI contracts.
use super::*;

/// [`run_json`] for the tests that also assert on the diagnostic text: the same
/// JSON-to-file report, returning stderr alongside the parsed report.
pub(super) fn run_json_with_stderr(
    root: &std::path::Path,
    expected: ExitCode,
) -> (String, serde_json::Value) {
    let prefix = root.join("report").into_os_string().into_string().unwrap();
    let (code, _, stderr) = run_cli(root, &["--reporters", "json", "--output", &prefix]);
    assert_eq!(
        code,
        Some(expected.code()),
        "the JSON report run must have the expected outcome: {stderr}"
    );
    (stderr, read_json_report(&root.join("report")))
}

// ---------------------------------------------------------------------------------------------
// Rows specified by the 2026-09-27 tests-implementation plan (S2/S12 blocks)
// ---------------------------------------------------------------------------------------------

/// Runs the real binary over `root` and returns its stderr, for the diagnostic-path rows.
pub(super) fn run_stderr(root: &std::path::Path, expected: ExitCode) -> String {
    let output = assert_cmd::Command::cargo_bin("vitest-dedup")
        .unwrap()
        .arg(root)
        .args(["--reporters", "json", "--output"])
        .arg(root.join("report"))
        .output()
        .expect("binary runs");
    assert_eq!(
        output.status.code(),
        Some(expected.code()),
        "the stderr fixture must have the expected process outcome"
    );
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Writes the one file whose analysis carries a diagnostic: a fatal parse error.
pub(super) fn write_broken_parse_file(root: &std::path::Path) {
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/broken.test.ts"), "test(: broken {\n").unwrap();
}

/// Write a registration helper chain past the existing expansion-depth boundary.
pub(super) fn write_deep_helper_file(root: &std::path::Path) {
    std::fs::write(root.join("src/deep-helper.test.ts"), {
        let mut lines = vec![
            "import { it, expect } from 'vitest';".to_owned(),
            "h0();".to_owned(),
        ];
        for level in 0..12 {
            lines.push(format!("function h{level}(){{ h{}(); }}", level + 1));
        }
        lines.push("function h12(){ it('deep', () => { expect(1).toBe(1); }); }".to_owned());
        lines.join("\n")
    })
    .unwrap();
}

/// Build every diagnostic path reached by the absolute-root stderr sweep.
pub(super) fn diagnostic_sweep_project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    write_broken_parse_file(dir.path());
    // A broken-parse file alone reaches exactly ONE of the sites that print a path, which is
    // how this sweep passed while two others still printed absolute paths: `discovery.rs`'s
    // governance-reason error and `main.rs`'s `includeSource` globals diagnostic, the latter
    // the untouched sibling of a site the same commit relativized. A sweep whose fixture
    // cannot reach a site is not sweeping it. Every shape below exists to reach one more.
    //
    // - an unresolved `test.projects` entry, so every discovered file draws a governance
    //   diagnostic and the project-map banner fires;
    // - a file whose every test has an unresolved context, so the blind-file listing prints;
    // - the broken-parse file above, for the extraction-diagnostic path.
    std::fs::create_dir_all(dir.path().join("pkg")).unwrap();
    std::fs::write(
        dir.path().join("pkg/api.spec.ts"),
        "import { it } from 'vitest'; it('works', () => {});\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("src/blind.test.ts"),
        "import { it, expect } from 'vitest';\n\
             import { rows } from './rows';\n\
             it.each(rows())('case %s', (v) => { expect(v).toBe(v); });\n",
    )
    .unwrap();
    // An in-source candidate admitted by a project whose own `globals` cannot be read: the
    // site that printed an absolute path while its sibling six lines below was relativized.
    std::fs::write(
        dir.path().join("src/in-source.ts"),
        "export const add = (a: number, b: number) => a + b;\n\
             if (import.meta.vitest) { test('adds', () => { expect(add(1, 1)).toBe(2); }); }\n",
    )
    .unwrap();
    // A helper chain past `MAX_HELPER_EXPANSION_DEPTH`, so S11's refusal diagnostic runs.
    // Without it that site printed an absolute path and this sweep could not see it: the
    // fixture reached no refusal at all. A sweep whose fixture cannot reach a site is not
    // sweeping it -- the same lesson as the four shapes above.
    write_deep_helper_file(dir.path());
    // Oversized, so discovery records a `SkippedFile` and the skipped-diagnostic loop runs.
    // Without this the loop never executes and its relativization is unasserted -- measured:
    // reverting it changed no test.
    std::fs::write(
        dir.path().join("src/huge.test.ts"),
        "x".repeat(discovery::MAX_SOURCE_FILE_BYTES as usize + 1),
    )
    .unwrap();
    std::fs::write(
        dir.path().join("vitest.config.ts"),
        "import { makeProjects } from './projects';\n\
             export default defineConfig({ test: { projects: [makeProjects('other'), \
             { test: { name: 'pkg', globals: someHelper(), \
             includeSource: ['src/**/*.ts'], include: ['pkg/**/*.spec.ts'] } }] } });",
    )
    .unwrap();
    dir
}
