#!/usr/bin/env node
// Runs the npm distribution's test suite and fails if it did not actually run tests.
//
// Same wrapper, same reason, as `run-action-tests.mjs`: `node --test <dir>` once resolved a
// directory to its entry point and reported "pass 1" over zero real tests, and a shell glob in an
// npm script does not expand at all under cmd.exe, so the Windows leg of CI would have run the
// suite over a literal `npm/test/*.test.mjs` path. Both failures look exactly like success.
//
// Files are enumerated here and passed explicitly, and the run is held to a floor on how many
// tests actually executed.
import { execFileSync } from 'node:child_process'
import { judgeTestSummary } from './lib/test-summary.mjs'
import { readdirSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..', '..')
const directory = join(root, 'npm', 'test')

export const MIN_NPM_FILES = 15 // At least 80% of the measured eighteen distribution suites.
export const MIN_NPM_TESTS = 172 // At least 80% of the measured 214-test population, including one skip.


/** Enumerate distribution suites and enforce their executed work floor. */
export function runNpmTests({ read = readdirSync, run = execFileSync, write = text => process.stdout.write(text), error = console.error } = {}) {
  const files = read(directory)
    .filter((name) => name.endsWith('.test.mjs'))
    .sort()
    .map((name) => join('npm', 'test', name))


  if (files.length < MIN_NPM_FILES) {
    error(`found ${files.length} npm test file(s) in ${directory}, expected >= ${MIN_NPM_FILES}`)
    return 1
  }

  let output
  let failed = false
  try {
    output = run(process.execPath, ['--test', ...files], { cwd: root, encoding: 'utf8' })
  } catch (error) {
    if (error.stdout === undefined) throw error
    output = error.stdout
    failed = true
  }
  write(output)

  const result = judgeTestSummary(output, { failed, minimumTests: MIN_NPM_TESTS, allowSkipped: true })
  if (result.problem) {
    error(`\nFAIL: ${result.problem}`)
    return 1
  }
  write(`\nok: ${files.length} npm test files, ${result.pass} passed, ${result.skipped} skipped\n`)
  return 0
}

if (resolve(process.argv[1] ?? '') === fileURLToPath(import.meta.url)) {
  process.exitCode = runNpmTests()
}
