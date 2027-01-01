//! Regression controls for namespace config.

/// Owned cases for the isolation cases matrix.
pub(super) const ISOLATION_CASES: &[(&str, usize)] = &[
    // Vitest's default is a registry per test file.
    ("export default { test: { environment: 'node' } }", 1),
    ("export default {}", 1),
    (
        "export default { test: { testTimeout: 10000, hookTimeout: 0 } };",
        1,
    ),
    ("export default { test: { testTimeout: 10000 * 2 } };", 0),
    ("export default { test: { silent: true } };", 1),
    ("export default { test: { silent: false } };", 1),
    ("export default { test: { silent: !missing() } };", 0),
    (
        "import { /* config */ defineConfig } from 'vitest/config';\n\
             export default defineConfig({ test: { isolate: true } });",
        0,
    ),
    (
        "import { defineConfig as defineConfig } from 'vite';\n\
             export default defineConfig({});",
        0,
    ),
    (
        "import { defineConfig } from 'v\\u0069te';\nexport default defineConfig({});",
        0,
    ),
    (
        "import { defineConfig } from 'vite';\nexport default defineConfig<{}>({});",
        0,
    ),
    (
        "import { defineConfig } from 'vite';\nexport default defineConfig({},);",
        0,
    ),
    (
        "import { defineConfig } from 'vite';\nexport default defineConfig({} /* , */);",
        1,
    ),
    (
        "import { defineConfig } from 'vite';\nexport default defineConfig({});\nexport {};",
        0,
    ),
    (
        "import { defineConfig } from 'vite';\nexport {};\nexport default defineConfig({});",
        1,
    ),
    (
        "import { defineConfig } from 'vite';\nexport default defineConfig(/* config */ {});",
        1,
    ),
    (
        "import { defineConfig } from 'vite';\n\
             export default defineConfig({ test: { setupFiles: [/* none */] } });",
        0,
    ),
    (
        "import { defineConfig } from 'vite';\n\
             export default defineConfig({ test: { environment: /* default */ 'node' } });",
        0,
    ),
    (
        "import { defineConfig } from 'vite';\n\
             export default defineConfig({ test: { setupFiles: [], environment: 'node' } });",
        1,
    ),
    (
        "export default { test: { setupFiles: [/* none */], environment: /* default */ 'node' } };",
        1,
    ),
    (
        "import { defineConfig as config } from 'vite';\n\
             export default config({ test: { isolate: true } });",
        0,
    ),
    (
        "import { defineConfig as __vite_injected_original_dirname } from 'vite';\n\
             export default __vite_injected_original_dirname({});",
        0,
    ),
    ("throw new Error('config failed');\nexport default {}", 0),
    ("export default { test: { retry: missing() } }", 0),
    (
        "export default { test: { globalSetup: ['./setup.ts'] } }",
        0,
    ),
    (
        "import { defineConfig } from 'vitest/config'\n\
             export default defineConfig({ test: { isolate: true } })",
        1,
    ),
    // A type specifier beside the wrapper binds nothing of the wrapper's own.
    (
        "import { defineConfig, type UserConfig } from 'vitest/config'\n\
             export default defineConfig({ test: { isolate: true } })",
        1,
    ),
    ("export default { isolate: true }", 1),
    ("export default { test: { isolate: false } }", 0),
    ("export default { isolate: false }", 0),
    (
        "export default { isolate: true, test: { isolate: false } }",
        0,
    ),
    ("export default { test: { isolate: process.env.CI } }", 0),
    ("export default { test: { isolate: true && false } }", 0),
    (
        "export default { test: { isolate: true ? false : true } }",
        0,
    ),
    ("export default { test: { isolate: true as boolean } }", 0),
    (
        "const isolate = false;\nexport default { test: { isolate } }",
        0,
    ),
    ("export default { test: { 'isolate': false } }", 0),
    (
        "const base = { isolate: false };\nexport default { test: { ...base } }",
        0,
    ),
    (
        "export default { test: { get isolate() { return false } } }",
        0,
    ),
    ("export default { test: { pool: 'vmThreads' } }", 0),
    ("export default { test: { pool } }", 0),
    ("export default { test: { pool: 'forks' } }", 1),
    ("export default { test: { browser: { enabled: true } } }", 0),
    ("export default { test: { extends: './base.ts' } }", 0),
    ("export default { extends: './base.ts' }", 0),
    ("export default { test: { projects: ['packages/*'] } }", 0),
    // A plugin, an alias or a resolve option can redirect what an import evaluates to.
    ("export default { plugins: [react()], test: {} }", 0),
    (
        "export default { test: { alias: { './helper': './empty' } } }",
        0,
    ),
    (
        "export default { resolve: { extensions: ['.js'] }, test: {} }",
        0,
    ),
    (
        "export default { test: { poolOptions: { threads: { isolate: false } } } }",
        0,
    ),
    // The default export is the file's last statement, and one object literal.
    (
        "export default mergeConfig({ test: {} }, { test: { isolate: false } })",
        0,
    ),
    (
        "export default { test: {} } && { test: { isolate: false } }",
        0,
    ),
    (
        "export default { test: { pool: 'forks' && 'vmThreads' } }",
        0,
    ),
    (
        "export default { test: { isolate: true } }\nexport const later = 1;",
        0,
    ),
    // A setup file runs in the test file's registry before it, and can mock the helper.
    ("export default { test: { setupFiles: ['./setup.ts'] } }", 0),
    ("export default { test: { setupFiles: [] } }", 1),
    (
        "export default { test: { experimental: { vmThreads: true } } }",
        0,
    ),
    (
        "export default { test: { poolMatchGlobs: [['**/*.test.ts', 'vmThreads']] } }",
        0,
    ),
    // A custom runner collects a file its own way.
    ("export default { test: { runner: './custom.ts' } }", 0),
    ("export default { test: { typecheck: { only: true } } }", 0),
    ("export default { then: (done) => done({}) }", 0),
    // The configuration object holds nothing but the framework's own object: an asset
    // rule would serve the helper as a file.
    (
        "export default { assetsInclude: ['**/helper.ts'], test: {} }",
        0,
    ),
    // One of the project's own environments runs its setup before the test file.
    (
        "export default { test: { environment: './custom-env.ts' } }",
        0,
    ),
    ("export default { test: { environment: 'happy-dom' } }", 1),
    // A dependency option can hand the helper to the runtime's own loader, which resolves
    // the helper's own imports its own way.
    (
        "export default { test: { deps: { moduleDirectories: ['src'] } } }",
        0,
    ),
    (
        "export default { test: { server: { deps: { external: ['./helper'] } } } }",
        0,
    ),
    // Another line terminator ends a comment the mask reads to its line feed.
    (
        "export default { test: { // note\r isolate: false,\n } }",
        0,
    ),
    ("export default ({ mode }) => ({ test: {} })", 0),
    ("export default { test: { testNamePattern: /a/ } }", 0),
    ("module.exports = { test: { isolate: false } }", 0),
    ("export default { test: { isolate: false", 0),
    ("export default { test: 1 }", 0),
];
