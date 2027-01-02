import { sep } from 'node:path'

export const MIN_TOKENS = 50
export const MIN_LINES = 5

// jscpd skips a file over `--max-lines` lines or `--max-size` bytes without saying so. Both are
// raised far past anything in this repository; the per-scope exact file-count assertion is what
// actually guarantees nothing was skipped.


// ---------------------------------------------------------------------------------------------
// THE RATCHET. Each `maxPercentage` is the value measured when the scope was added, carried to
// two decimals with no slack: jscpd is pinned and the detection is deterministic, so there is no
// tool drift for a tolerance to absorb. Adding a clone-free file LOWERS a percentage; only new
// duplication raises it.
//
// To tighten: lower one number. That is the whole workflow. Do not raise one without saying why
// in the commit message -- a raised ceiling is the ratchet running backwards.
// ---------------------------------------------------------------------------------------------
// The target is separate from the per-scope enforced ceilings below.
export const TARGET_PERCENTAGE = 1.0

export const THRESHOLDS = {
  // Both production scopes reached 0.00 on 2026-09-30 -- every clone the pinned jscpd
  // configuration can see was removed, so the bar for them is now zero and a ceiling is no
  // longer a ratchet value but a regression. The two test scopes still ratchet toward the bar.
  rust: 0.0, // 2026-09-30: 0 clones, 0 duplicated lines
  // 2026-10-13 public-repository baseline: 223 duplicated lines / 28 clones. This records the
  // imported tree as it exists; reducing the inherited repetition remains follow-up work.
  // 2026-11-04: 0.65 -> 0.83 with the earlier analyzer's tests deleted: duplicated lines fell
  // 415 -> 289, but the scope's lines fell 64,890 -> 34,801, and no clone was added.
  'rust-tests': 0.83,
  // Full integration/support population, measured separately so the original ceiling remains.
  'rust-all-tests': 1.30,
  // 2026-10-13 public-repository baseline: 5 duplicated lines / 1 clone. The prior zero ceiling
  // no longer described the imported tree, so it made every unrelated PR fail.
  js: 0.04,
  // 2026-10-13 public-repository baseline: 23 duplicated lines / 3 clones. This is still below
  // the owner's 1% bar and leaves no headroom above the measured value.
  'js-tests': 0.45,
}

/**
 * A scope is a set of files, a jscpd format, and a floor on how much there is to measure.
 *
 * `minFiles` / `minLines` are the work-performed floors: they are deliberately well under the
 * current
 * counts, because their job is to catch a glob that stopped matching, not to track growth.
 */
export const SCOPES = [
  {
    id: 'rust',
    what: 'production Rust (src/, `#[cfg(test)] mod` removed)',
    format: 'rust',
    minFiles: 20,
    minLines: 12_000,
  },
  {
    id: 'rust-tests',
    what: 'original Rust unit and CLI test population',
    format: 'rust',
    minFiles: 18,
    minLines: 10_000,
  },
  {
    id: 'rust-all-tests',
    what: 'all Rust unit, integration and support tests',
    format: 'rust',
    minFiles: 238,
    minLines: 62_100,
  },
  {
    id: 'js',
    what: 'production JS (npm/bin, npm/lib, scripts/, the Action)',
    format: 'javascript',
    minFiles: 20,
    minLines: 3_500,
  },
  {
    id: 'js-tests',
    what: 'JS test suites (npm/test/, scripts/**/*.test.mjs, the Action suite)',
    format: 'javascript',
    minFiles: 9,
    minLines: 1_500,
  },
]

// Globs are relative to the repository root. `fixtures/` and `examples/` appear nowhere on
// purpose -- see the header.
// Keep measuring the CLI suites after their move from src/ to integration targets.
export const RUST_SOURCES = ['src/**/*.rs', 'tests/**/*.rs']
export const JS_PRODUCTION = [
  'npm/bin/**/*.js',
  'npm/lib/**/*.mjs',
  'scripts/**/*.mjs',
  '.github/actions/vitest-dedup/index.js',
  '.github/actions/vitest-dedup/*.mjs',
]
export const JS_TESTS = [
  'npm/test/**/*.mjs',
  'scripts/**/*.test.mjs',
  '.github/actions/vitest-dedup/index.test.mjs',
]

/** Conventional test files and the instrumented cfg(test) path module owned by confine.rs. */
export const isTestOnlyRustFile = (path) =>
  path === `src${sep}confine${sep}contracts.rs` ||
  path.endsWith(`${sep}tests.rs`) || path.split(sep).slice(0, -1).includes('tests')

/** Preserve the original test population while also measuring all integration sources. */
export function legacyRustTest(path) {
  return path.startsWith(`src${sep}`) || path === `tests${sep}cli_process.rs` ||
    path === `tests${sep}imported_delivery.rs` || path.startsWith(`tests${sep}imported_delivery${sep}`)
}

/** Reject truncated, substituted or implausible measurement populations before applying a percentage. */
export function measurementFloorViolations(scope, staged, measured) {
  const problems = []
  const stagedFiles = staged.size
  const stagedLines = [...staged.values()].reduce((sum, file) => sum + file.lines, 0)

  if (stagedFiles < scope.minFiles) {
    problems.push(
      `staged only ${stagedFiles} file(s), floor is ${scope.minFiles}. The glob for this scope ` +
        'matched almost nothing, so any percentage it produced is about almost nothing.',
    )
  }
  if (stagedLines < scope.minLines) {
    problems.push(
      `staged only ${stagedLines} line(s), floor is ${scope.minLines}. See above -- a percentage ` +
        'over a handful of lines is noise wearing a measurement costume.',
    )
  }
  const stagedNames = new Set([...staged.keys()].map(sourceName))
  const reportedNames = new Set(Object.keys(measured.sources).map(sourceName))
  const analyzed = Object.keys(measured.sources).length
  const unexpected = [...reportedNames].filter((path) => !stagedNames.has(path))
  if (analyzed !== stagedFiles || reportedNames.size !== analyzed || unexpected.length > 0) {
    const missing = [...stagedNames].filter((path) => !reportedNames.has(path))
    problems.push(
      `jscpd analyzed ${analyzed} of ${stagedFiles} staged file(s). jscpd SKIPS oversized ` +
        'sources silently (--max-lines / --max-size), so a mismatch means the percentage is ' +
        `computed over a subset. Unanalyzed: ${missing.slice(0, 5).join(', ')}` +
        `${missing.length > 5 ? ` (+${missing.length - 5} more)` : ''}; ` +
        `Unexpected: ${unexpected.slice(0, 5).join(', ')}`,
    )
  }
  if (measured.total.lines <= 0 || measured.total.tokens <= 0) {
    problems.push(
      `jscpd counted ${measured.total.lines} line(s) and ${measured.total.tokens} token(s). ` +
        'Zero work was performed.',
    )
  }
  return problems
}

/** Native and jscpd path separators identify the same staged relative source. */
const sourceName = (path) => path.replaceAll('\\', '/').replace(/^\.\//, '')
