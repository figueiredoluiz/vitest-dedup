//! project fixtures for the process-level CLI contracts.

// -- End-to-end: carrying an `includeSource` project's `globals` through to analysis -----
//
// Regression coverage for project-specific globals: `discovery::discover`
// resolves in-source-testing candidates (`test.includeSource`) against a project's globs,
// but until this fix that governing project was never carried forward, so `main.rs` resolved
// `globals` for such a file from path globs alone (`ProjectSet::globals_for`), found no
// governing project, and silently fell back to the repository-wide answer -- `Disabled` in a
// `test.projects` monorepo. These tests run the actual binary end to end (not just
// `discovery::discover`) so a regression in *either* half of the fix (discovery carrying the
// value, or `main.rs` consuming it) is caught.

/// An ambient `test(...)` call -- no import, no `import.meta.vitest` destructure -- inside an
/// `if (import.meta.vitest)` guard. This is deliberately *not*
/// `fixtures/insource/in-source-basic.ts`'s destructured form: that form binds `test`
/// explicitly and is recognized as Vitest regardless of `globals`, so it cannot exercise the
/// defect here. Only an ambient binding is statically indistinguishable from Mocha/Jasmine
/// without knowing the project's `globals` setting -- which is exactly the fact that was
/// getting lost.
pub(super) const AMBIENT_IN_SOURCE_TEST: &str = r#"
        export function add(a: number, b: number) {
            return a + b;
        }

        if (import.meta.vitest) {
            test('add works', () => {
                expect(add(1, 1)).toBe(2);
            });
        }
    "#;

/// An ordinary, always-recognized Vitest test (explicit import, no ambient binding). Every
/// fixture also gets this file so `run()`'s zero-extraction guard does not mark the whole
/// run incomplete when the in-source file yields no tests. This isolates the
/// `project_globals` behavior each fixture exercises.
pub(super) const ORDINARY_TEST: &str = r#"
        import { test, expect } from 'vitest';

        test('ordinary works', () => {
            expect(1 + 1).toBe(2);
        });
    "#;

/// Write a Vitest config and companion ordinary/in-source test fixtures beneath root.
pub(super) fn write_project(root: &std::path::Path, config_test_body: &str) {
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join("vitest.config.ts"),
        format!("export default defineConfig({{ test: {{ {config_test_body} }} }});"),
    )
    .unwrap();
    std::fs::write(root.join("src/thing.ts"), AMBIENT_IN_SOURCE_TEST).unwrap();
    std::fs::write(root.join("src/companion.test.ts"), ORDINARY_TEST).unwrap();
}

// -- The ordinary (non-`includeSource`) path must fail closed on -
// -- an unreadable governing project's `globals`, the same way the `includeSource` path      -
// -- above already does. -----------------------------------------------------------------

/// An ambient `test(...)` call with no import and no `import.meta.vitest` guard -- an
/// ordinary test file, not an in-source one, so this exercises the plain `else` branch in
/// `run()` (`ProjectSet::governed_globals_for`), not the `file.project_globals` arm above.
pub(super) const AMBIENT_ORDINARY_TEST: &str = r#"
        test('ambient works', () => {
            expect(1 + 1).toBe(2);
        });
    "#;

/// A `test.projects` monorepo with one sub-project whose `globals` is a non-literal
/// expression this analyzer cannot read statically -- `GlobalsDetection::Unknown` -- and
/// which governs every file under `sub/`.
pub(super) fn write_projects_config(root: &std::path::Path) {
    std::fs::create_dir_all(root.join("sub")).unwrap();
    std::fs::write(
        root.join("vitest.config.ts"),
        r#"export default defineConfig({
                test: {
                    projects: [
                        {
                            test: {
                                name: 'sub',
                                include: ['sub/**/*.test.ts'],
                                globals: someHelper(),
                            },
                        },
                    ],
                },
            });"#,
    )
    .unwrap();
    std::fs::write(root.join("sub/ambient.test.ts"), AMBIENT_ORDINARY_TEST).unwrap();
    // Always recognized regardless of `globals` (explicit import), so `tests` is never empty
    // on its own -- same reasoning as `ORDINARY_TEST`'s doc comment above.
    std::fs::write(root.join("sub/companion.test.ts"), ORDINARY_TEST).unwrap();
}

// =========================================================================================
// Baseline and changed-file modes, end to end through the real binary.
//
// `vitest_dedup::modes` unit-tests matching and git plumbing, and `analysis::tests` pins what a
// baselined finding does to the gate. What neither can reach is the thing a user actually
// depends on: the process exit code, and whether the finding is still on screen. Both are
// asserted here against the built binary, because the contract is "exit 0 *and* you can still
// see it", and a test that checked only one half would pass while the other half regressed.
// =========================================================================================

/// Two tests with the same normalized body in one file: one `duplicate-test` finding at Error
/// severity, which fails the default quality gate.
pub(super) const DUPLICATE_PAIR: &str = r#"
        import { test, expect } from 'vitest';

        test('adds numbers', () => {
            const total = 1 + 1;
            expect(total).toBe(2);
        });

        test('adds numbers, again', () => {
            const total = 1 + 1;
            expect(total).toBe(2);
        });
    "#;

/// A second, independent duplicate pair, for "one new finding appeared" scenarios.
pub(super) const OTHER_DUPLICATE_PAIR: &str = r#"
        import { test, expect } from 'vitest';

        test('subtracts numbers', () => {
            const total = 5 - 3;
            expect(total).toBe(2);
        });

        test('subtracts numbers, again', () => {
            const total = 5 - 3;
            expect(total).toBe(2);
        });
    "#;

/// A file with nothing duplicated in it.
pub(super) const CLEAN_TESTS: &str = r#"
        import { test, expect } from 'vitest';

        test('multiplies', () => {
            expect(3 * 4).toBe(12);
        });

        test('divides', () => {
            expect(12 / 4).toBe(3);
        });
    "#;
