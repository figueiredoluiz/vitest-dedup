#!/usr/bin/env node
// Runs the GitHub Action's test suite and fails if it did not actually run tests.
//
// The floor is the point of this wrapper. CI previously invoked
// `node --test .github/actions/vitest-dedup/`, and Node resolved that directory to its `index.js`
// entry point, executed it as a single module, and reported "pass 1" — a green check over ZERO of
// the 49 real tests, for months of commits. A suite that silently runs nothing is worse than one
// that fails, because it is indistinguishable from success.
//
// Same failure class the fixture corpus gate guards against, and the reason that gate asserts an
// extraction count rather than only "no findings".
import { execFileSync } from 'node:child_process'
import { judgeTestSummary } from './lib/test-summary.mjs'
import { randomUUID } from 'node:crypto'
import { fileURLToPath } from 'node:url'
import { resolve } from 'node:path'

const FILE = '.github/actions/vitest-dedup/index.test.mjs'
export const MIN_ACTION_TESTS = 133 // At least 80% of the measured 166-test Action suite.

/** Run the real Action suite, keeping captured fixture annotations inert. */
export function runActionTests({ run = execFileSync, write = text => process.stdout.write(text), error = console.error } = {}) {
  let output
  let failed = false
  try {
    output = run(process.execPath, ['--test', FILE], { cwd: fileURLToPath(new URL('../../', import.meta.url)), encoding: 'utf8', maxBuffer: 4 * 1024 * 1024 })
  } catch (error) {
    if (error.stdout === undefined) throw error
    output = error.stdout
    failed = true
  }

  // Negative Action tests intentionally print ::error:: and ::warning:: messages. When this
  // wrapper replays their captured stdout in Actions, those strings would become annotations on a
  // green CI job. Pause workflow-command processing only around the captured test output; the
  // wrapper's own failure diagnostics below must still be visible to the runner.
  const stopToken = randomUUID()
  write(`::stop-commands::${stopToken}\n`)
  try {
    write(output)
    if (!output.endsWith('\n')) write('\n')
  } finally {
    write(`::${stopToken}::\n`)
  }

  const result = judgeTestSummary(output, { failed, minimumTests: MIN_ACTION_TESTS })
  if (result.problem) {
    error(`FAIL: ${result.problem}.`)
    return 1
  }
  write(`ok: ${result.pass} action tests ran and passed.\n`)
  return 0
}

if (resolve(process.argv[1] ?? '') === fileURLToPath(import.meta.url)) {
  process.exitCode = runActionTests()
}
