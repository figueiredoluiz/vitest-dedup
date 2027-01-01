#!/usr/bin/env node
// Test-coverage ratchet, per module, for both languages in this repository.
//
// Usage: `node scripts/check/check-coverage.mjs [--rust] [--js]` (neither flag means both).
// `--rust-inventory` is a separate, source-only advisory for the quick lane.
//
// ## The destination, and why this is not it
//
// The owner's bar is **above 98%**. Measured 2026-09-18: Rust is 87.84% line / 86.24% region /
// 89.31% function, and the JavaScript had **no coverage measurement at all** -- not a low number,
// an absent one. Pinning this at 98% today would fail on its first run and be routed around
// within a week.
//
// So, like `check-duplication.mjs`, this is a ratchet: the floors in `RUST_MODULES` and
// `JS_MODULES` are what was measured when each module was added, tightening one is a one-line
// edit, and the target is recorded next to them so the direction is not in doubt. Closing the gap
// to the target is tracked in the open issues, not here.
//
// ## Per module, not just a total
//
// A total is the wrong unit for this project. The weakest module can also be the one where the
// adjudicated false positives live -- the earlier analyzer's fingerprint module was both, at 71.3%.
// A single total would let such a module slide from 71% to 60% while `main.rs` picking up a few
// tests held the average still. Every module carries its own floor; a regression names the file.
//
// ## Why nothing is excluded, which is a decision and not an omission
//
// Some of the uncovered code is deliberately unreachable in a test: the recursion depth guards in
// `fingerprint.rs`, the `degraded` fallbacks, match arms that exist so the compiler proves the
// match is total. The tempting move is an exclusion list. It is refused here, for a reason this
// repository already holds elsewhere: an exclusion list has to be maintained by whoever is trying
// to make the number go up, and the cheapest way to satisfy a coverage floor over a depth guard is
// a test asserting *that the guard exists* rather than that it works. That shape is treated as a
// defect here, not a win -- it is the same shape as a fix whose only test is the bug it fixed --
// and a gate that rewards it is a net loss even if the percentage improves.
//
// The floors absorb it instead. Each floor is the value measured *with* the defensive code
// counted as uncovered, so the gate never asks anyone to cover it -- it only asks that the module
// not get worse. When a module's floor is eventually raised toward 98%, the conversation about
// which lines are genuinely unreachable happens then, in a diff, with a human deciding -- not
// silently, in a list, today.
//
// Two measurement caveats, recorded because a number whose caveats are not written down becomes a
// claim nobody can check:
//
//   1. **Rust: inline `#[cfg(test)] mod tests` bodies are counted.** `cargo-llvm-cov` excludes
//      whole test-only files (a `tests.rs` beside its module does not appear in its report) but has no
//      region-level notion of `#[cfg(test)]`, so the instrumented test functions inside a
//      production file count as covered lines. `reporters/html.rs` is 909 lines of which 540 are
//      its test module, and llvm-cov counts 608 instrumented lines for it. The reported figure is
//      therefore *higher* than production-only coverage would be, by a factor that varies per
//      module. It is stable per module, so the ratchet still works; the absolute number is
//      optimistic and should not be quoted as production coverage.
//   2. **JS: Node's coverage denominator is every line of the file**, blank and comment lines
//      included, where llvm-cov counts only instrumented lines. The two percentages are not
//      comparable to each other. Each is comparable to its own history, which is what a ratchet
//      needs.
//
// ## This gate asserts a floor on work performed
//
// A coverage run that executes no tests reports no coverage, and "no report" is one bad `catch`
// away from printing as a pass. Both halves therefore assert:
//
//   - the report file exists and parses (a missing report is a failure, never 0%);
//   - the test run actually ran tests, against a floor on the count parsed out of its own output;
//   - **every module named in the thresholds table appears in the report**. A module vanishing
//     from the report is the silent failure mode that matters here: it looks exactly like the
//     module being fine.
//   - no production source file is unaccounted for -- every file matched by the scope globs must
//     either carry a floor or be named in `JS_NOT_MEASURED` with a reason. A new file cannot
//     arrive uncovered and unnoticed.
import { mkdtempSync, readFileSync, rmSync } from 'node:fs'
import * as fs from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join, relative, resolve, sep } from 'node:path'
import { fileURLToPath } from 'node:url'
import { stripVTControlCharacters } from 'node:util'
import { coverageOnHost, rustInventoryCandidates } from './lib/coverage-platform.mjs'
import { rustCoverageData } from './lib/coverage-rust-report.mjs'
import { checkRustTestCount, checkRustTestTargets } from './lib/coverage-rust-run.mjs'
import { runRustCoverage, readRustCoverageReport } from './lib/coverage-rust-process.mjs'
import { reportRustModules, reportRustTotals } from './lib/coverage-rust-grade.mjs'
import { runJsCoverage } from './lib/coverage-js-run.mjs'
import { parseLcov } from './lib/coverage-js-lcov.mjs'
import { reportJsModules, reportJsTotals } from './lib/coverage-js-report.mjs'
import { jsTestSummary } from './lib/coverage-js-summary.mjs'
import { JS_MIN_TESTS, JS_MODULES, JS_NOT_MEASURED, JS_TOTAL } from './lib/coverage-js-policy.mjs'
import { RUST_MIN_INSTRUMENTED_LINES, RUST_MIN_TESTS, RUST_MODULES, RUST_TOTALS } from './lib/coverage-rust-policy.mjs'

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '..', '..')

// `devEngines.runtime` in `package.json` mirrors the pinned Vitest dependency's `engines` range (Node 22.12+,
// 24 or 26+): Vitest is the differential-title harness's runtime oracle, and a developer Node it
// does not support must fail `npm ci` by name rather than run the harness on it. `engines.node`
// stays at 20 for the published launcher, which needs none of this and never installs
// devDependencies. This gate's own floor is 22.5 — what `fs.globSync` needs — which that range
// implies. Asserted here too so a
// direct `node scripts/check/check-coverage.mjs` on an older runtime names the version instead of
// dying on `globSync is not a function` or on an unrecognized `--test-coverage-exclude`.
const NODE_FLOOR = [22, 5]
{
  const [major, minor] = process.versions.node.split('.').map(Number)
  if (major < NODE_FLOOR[0] || (major === NODE_FLOOR[0] && minor < NODE_FLOOR[1])) {
    console.error(
      `this gate needs Node >= ${NODE_FLOOR.join('.')} (fs.globSync, --test-coverage-exclude); ` +
        `this is ${process.versions.node}. package.json's devEngines records a range that implies it.`,
    )
    process.exit(2)
  }
}

// Bound *after* the version guard above, deliberately. `fs.globSync` landed in Node 22, so a named
// static import of it fails at module-link time on Node 20 -- before any code in this file runs,
// including the guard whose entire purpose is to say which version is needed. A namespace import
// links on every version, so the guard speaks first and the diagnostic is reachable on exactly
// the versions it diagnoses.
const globSync = fs.globSync

const TARGET_PERCENTAGE = 98 // The owner's bar. Not yet reachable; MINIMUM ratchets toward it.

/** The coverage suites: explicit gate/dev entries and the owned library/npm test globs. */
const JS_TEST_FILES = [
  'scripts/dev/verify.test.mjs',
  'scripts/dev/verify-contracts-1.test.mjs',
  'scripts/dev/verify-contracts-2.test.mjs',
  'scripts/dev/verify-contracts-3.test.mjs',
  'scripts/dev/verify-contracts-4.test.mjs',
  'scripts/dev/verify-contracts-5.test.mjs',
  'scripts/dev/verify-scope.test.mjs',
  'scripts/dev/cargo-tests.test.mjs',
  'scripts/dev/dev-tools.test.mjs',
  'scripts/dev/proof-command.test.mjs',
  'scripts/dev/route-variants.test.mjs',
  'scripts/check/check-docstrings.test.mjs',
  'scripts/check/check-doc-character-controls.test.mjs',
  'scripts/check/check-name-source-controls.test.mjs',
  ...globSync('npm/test/*.test.mjs', { cwd: ROOT }).sort(),
  ...globSync('scripts/check/lib/*.test.mjs', { cwd: ROOT }).sort(),
  'scripts/check/evaluate-corpus.test.mjs',
  'scripts/check/check-output-equivalence.test.mjs',
  'scripts/check/check-doc-accuracy.test.mjs',
  'scripts/check/check-doc-constants.test.mjs',
  'scripts/check/check-doc-fences.test.mjs',
  'scripts/check/check-doc-source-controls.test.mjs',
  'scripts/check/check-mutation-score.test.mjs',
  'scripts/check/check-mutation-cli.test.mjs',
  'scripts/check/check-name-leak.test.mjs',
  'scripts/check/check-behavior-runtime.test.mjs',
  'scripts/check/check-secret-scan.test.mjs',
  'scripts/check/check-fixture-smoke.test.mjs',
  '.github/actions/vitest-dedup/index.test.mjs',
]

const JS_PRODUCTION_GLOBS = [
  'npm/bin/**/*.js',
  'npm/lib/**/*.mjs',
  'scripts/**/*.mjs',
  '.github/actions/vitest-dedup/index.js',
  '.github/actions/vitest-dedup/*.mjs',
]

/** Normalizes paths from platform-specific coverage reports to the recorded POSIX keys. */
const posix = (path) => path.split(sep).join('/')

/**
 * Deletes a half's scratch directory, unless `VITEST_DEDUP_KEEP_COVERAGE_LOG` asks to keep it.
 *
 * The env var previously printed a path to a file nothing had written, from a `finally` block that
 * had already deleted the directory it named -- so the one facility for debugging this gate
 * advertised an artefact that never existed. Both halves now write their captured output into the
 * directory and this decides its fate, so the notice is true for the Rust half and the JS half
 * alike.
 */
function keepOrRemove(work, what) {
  if (process.env.VITEST_DEDUP_KEEP_COVERAGE_LOG) {
    console.error(`(kept: ${what})`)
    return
  }
  rmSync(work, { recursive: true, force: true })
}

// ---------------------------------------------------------------------------------------------
// Rust
// ---------------------------------------------------------------------------------------------

/** Grade a parsed Rust report against the instrumented population and module policy. */
function reportRustMeasurement(failures, report, ran) {
  const data = rustCoverageData(report)
  const instrumented = data.totals.lines?.count
  if (instrumented < RUST_MIN_INSTRUMENTED_LINES) {
    failures.push(
      `rust: only ${instrumented} instrumented line(s), floor is ` +
        `${RUST_MIN_INSTRUMENTED_LINES}. The report covers a fraction of the crate.`,
    )
  }

  const measured = new Map(
    data.files.map((file) => [posix(relative(ROOT, file.filename)), file.summary]),
  )

  reportRustModules(failures, { measured, modules: RUST_MODULES })
  reportRustTotals(failures, {
    totals: data.totals, policy: RUST_TOTALS, target: TARGET_PERCENTAGE, ran,
  })
}

/** Runs instrumented Rust tests and checks each measured module against its recorded floor. */
function checkRust(failures) {
  const work = mkdtempSync(join(tmpdir(), 'vitest-dedup-cov-rust-'))
  const reportPath = join(work, 'rust-cov.json')
  const logPath = join(work, 'rust-cov.log')
  try {
    const log = runRustCoverage(ROOT, reportPath, logPath)

    // Retain count failures before target inventory, which can itself fail to read.
    const ran = checkRustTestCount(log, RUST_MIN_TESTS, failures)
    checkRustTestTargets(
      log,
      globSync('tests/*.rs', { cwd: ROOT }).map(path => path.replaceAll('\\', '/')).sort(),
      failures,
    )

    const report = readRustCoverageReport(reportPath)
    reportRustMeasurement(failures, report, ran)
  } finally {
    keepOrRemove(work, `cargo llvm-cov output at ${logPath}, report at ${reportPath}`)
  }
}

// ---------------------------------------------------------------------------------------------
// JavaScript
// ---------------------------------------------------------------------------------------------

/** Check the child result and count completed or intentionally skipped work. */
function checkJsRun(failures, capture, childFailed) {
  const { pass, fail, skipped } = jsTestSummary(capture.testLog)
  if (childFailed || fail > 0) {
    failures.push(
      `js: ${fail} test(s) failed during the coverage run (${capture.childResult}). Coverage measured ` +
        'against a failing suite is not a measurement.',
    )
  }
  // A floor on work performed. Skipped counts, for the same reason `run-npm-tests.mjs` counts
  // it: the install simulation legitimately skips without a release build and must not drag the floor down.
  const ran = pass + (Number.isFinite(skipped) ? skipped : 0)
  if (ran < JS_MIN_TESTS) {
    failures.push(
      `js: the coverage run executed ${ran} test(s) across ${JS_TEST_FILES.length} file(s), ` +
        `floor is ${JS_MIN_TESTS}.`,
    )
  }
  return ran
}

/** Read the existing scratch report and reject a measurement with no closed records. */
function readJsCoverageReport(lcovPath) {
  let lcov
  try {
    lcov = parseLcov(readFileSync(lcovPath, 'utf8'), posix)
  } catch (error) {
    throw new Error(
      `Node produced no parseable lcov report at ${lcovPath} (${error.message}). ` +
        'A missing report is a failed measurement, never 0% coverage.',
    )
  }
  if (lcov.size === 0) {
    throw new Error('the lcov report names no files; nothing was measured')
  }
  return lcov
}

/** Require an explicit floor or exclusion for every production module in scope. */
function checkJsInventory(failures, lcov) {
  // Nothing production may be silently absent: every file the scope globs match must either
  // carry a floor or be named, with a reason, in JS_NOT_MEASURED.
  const production = [...new Set(JS_PRODUCTION_GLOBS.flatMap((pattern) => globSync(pattern, { cwd: ROOT })))]
    .map(posix)
    .filter((path) => !path.includes('/node_modules/') && !path.endsWith('.test.mjs'))
    .sort()
  for (const module of production) {
    if (module in JS_MODULES || module in JS_NOT_MEASURED) continue
    failures.push(
      `js: "${module}" is production JavaScript with neither a coverage floor nor an entry in ` +
        'JS_NOT_MEASURED. Measure it, or record why it cannot be measured.',
    )
  }
  for (const module of Object.keys(JS_NOT_MEASURED)) {
    if (lcov.has(module)) {
      failures.push(
        `js: "${module}" is listed in JS_NOT_MEASURED but the run did measure it. Move it into ` +
          'JS_MODULES with its measured value -- the exemption is now a hole that is not there.',
      )
    }
  }
}

/** Print the retained child diagnostics in their existing order. */
function reportJsFailure(work, { testLog, childResult, childOutput }) {
  console.error(`JS coverage diagnostics kept in ${work}`)
  if (childResult) console.error(`Node test process: ${childResult}`)
  const failureSummary = /^✖ failing tests:/m.exec(testLog)
  if (failureSummary) console.error(testLog.slice(failureSummary.index, failureSummary.index + 4000).trim())
  else if (childOutput) console.error(stripVTControlCharacters(childOutput.slice(-4000)).trim())
}

/** Runs the enumerated JS suites and checks line coverage without treating missing files as zero. */
function checkJs(failures) {
  const work = mkdtempSync(join(tmpdir(), 'vitest-dedup-cov-js-'))
  const lcovPath = join(work, 'js-cov.lcov')
  const initialFailures = failures.length
  let passed = false
  const capture = { testLog: '', childResult: '', childOutput: '' }
  try {
    const childFailed = runJsCoverage({ root: ROOT, testFiles: JS_TEST_FILES, work, lcovPath }, capture)
    const ran = checkJsRun(failures, capture, childFailed)
    const lcov = readJsCoverageReport(lcovPath)

    const { measured, deferred } = coverageOnHost(JS_MODULES)
    const totals = reportJsModules(failures, { lcov, measured })

    checkJsInventory(failures, lcov)

    reportJsTotals(failures, {
      totals, deferred, ran, floor: JS_TOTAL, target: TARGET_PERCENTAGE,
      count: Object.keys(measured).length, unmeasured: Object.keys(JS_NOT_MEASURED).length, files: JS_TEST_FILES.length,
    })
    passed = failures.length === initialFailures
  } finally {
    if (passed) {
      keepOrRemove(work, `JS coverage diagnostics in ${work}`)
    } else {
      reportJsFailure(work, capture)
    }
  }
}

/** Report source modules that have not yet been assigned a measured floor. */
function reportRustInventory() {
    const files = globSync('src/**/*.rs', { cwd: ROOT }).map(posix)
    const candidates = rustInventoryCandidates(files, RUST_MODULES)
    if (candidates.length) {
      console.warn(`Rust coverage inventory advisory: ${candidates.length} source file(s) may need a floor.`)
      for (const path of candidates.slice(0, 20)) console.warn(`  ${path}`)
      console.warn('Use instrumented coverage to establish which files need a floor and its measured value.')
    }
}

/** Selects requested coverage gates and reports all floor failures together. */
function main() {
  const argv = process.argv.slice(2)
  if (argv.length === 1 && argv[0] === '--rust-inventory') return reportRustInventory()
  const unknown = argv.filter((flag) => flag !== '--rust' && flag !== '--js')
  if (unknown.length > 0) {
    console.error(`unknown argument(s): ${unknown.join(', ')}. Usage: [--rust] [--js] or --rust-inventory`)
    process.exit(2)
  }
  const wantRust = argv.length === 0 || argv.includes('--rust')
  const wantJs = argv.length === 0 || argv.includes('--js')

  const failures = []
  if (wantJs) checkJs(failures)
  if (wantRust) checkRust(failures)

  if (failures.length > 0) {
    console.error('\nFAIL: coverage gate')
    for (const failure of failures) console.error(`  ${failure}`)
    process.exit(1)
  }
  console.log('\nok: every applicable module measured, and none is below its recorded floor.')
}

if (resolve(process.argv[1] ?? '') === resolve(fileURLToPath(import.meta.url))) {
  try {
    main()
  } catch (error) {
    console.error(`\nFAIL: coverage gate could not complete a measurement.\n  ${error.message}`)
    process.exit(1)
  }
}
