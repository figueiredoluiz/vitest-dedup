import { spawnSync } from 'node:child_process'
import { readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { stripVTControlCharacters } from 'node:util'

/** Save the process outcome in memory before writing the diagnostic log. */
function recordChild(run, childLogPath, capture) {
  capture.childResult = run.error?.message ?? (run.signal ? `signal ${run.signal}` : `exit ${run.status}`)
  capture.childOutput = [run.stdout, run.stderr].filter(Boolean).join('\n')
  writeFileSync(childLogPath, `${capture.childResult}\n${capture.childOutput}`)
}

/**
 * Run the JS coverage subprocess and return whether it failed.
 * Update capture before writing or reading reports so the caller can still print diagnostics
 * when report capture throws.
 */
export function runJsCoverage({ root, testFiles, work, lcovPath }, capture) {
  const testLogPath = join(work, 'js-test.log')
  const childLogPath = join(work, 'js-child.log')
  const argv = [
    '--test',
    '--experimental-test-coverage',
    // The duplication gate measures the tests themselves.
    '--test-coverage-exclude=**/*.test.mjs',
    // A spawned Vitest worker can add the collection runner to this process's report on CI.
    // Exclude it explicitly so the measured files depend on this process's suites.
    '--test-coverage-exclude=**/collection-probe-runner.mjs',
    '--test-reporter=spec',
    `--test-reporter-destination=${testLogPath}`,
    '--test-reporter=lcov',
    `--test-reporter-destination=${lcovPath}`,
    ...testFiles,
  ]
  const run = spawnSync(process.execPath, argv, {
    cwd: root,
    encoding: 'utf8',
    stdio: ['ignore', 'pipe', 'pipe'],
    maxBuffer: 64 * 1024 * 1024,
  })
  recordChild(run, childLogPath, capture)

  try {
    capture.testLog = stripVTControlCharacters(readFileSync(testLogPath, 'utf8'))
  } catch {
    throw new Error(`the JS test run produced no report at ${testLogPath}`)
  }
  return Boolean(run.error) || run.status !== 0
}
