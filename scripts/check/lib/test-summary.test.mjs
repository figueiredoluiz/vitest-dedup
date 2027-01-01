import assert from 'node:assert/strict'
import test from 'node:test'
import { judgeTestSummary } from './test-summary.mjs'

const options = { minimumTests: 100 }
const summary = (pass, fail = 0, skip = 0) => `# pass ${pass}\n# fail ${fail}\n# skipped ${skip}\n`

test('a wrapper accepts the exact work floor and refuses its immediate lower neighbour', () => {
  assert.deepEqual(judgeTestSummary(summary(100), options), { pass: 100, fail: 0, skipped: 0, ran: 100, problem: null })
  assert.match(judgeTestSummary(summary(99), options).problem, /only 99.*at least 100/)
  assert.equal(judgeTestSummary('ℹ pass 100\nℹ fail 0\n', options).problem, null)
})

test('exit failure, failed tests and an absent or malformed summary fail closed', () => {
  assert.match(judgeTestSummary(summary(100), { ...options, failed: true }).problem, /failed/)
  assert.match(judgeTestSummary(summary(100, 1), options).problem, /1 test.*failed/)
  for (const output of ['', '# pass NaN\n# fail 0', '# pass 100', '# fail 0', 'x pass 100\nx fail 0']) {
    assert.match(judgeTestSummary(output, options).problem, /could not read/)
  }
})

test('only wrappers that explicitly permit skipped tests may count them toward work', () => {
  assert.match(judgeTestSummary(summary(99, 0, 1), options).problem, /only 99/)
  assert.equal(judgeTestSummary(summary(99, 0, 1), { ...options, allowSkipped: true }).ran, 100)
  assert.match(judgeTestSummary(summary(98, 0, 1), { ...options, allowSkipped: true }).problem, /only 99/)
})

test('overflowing or imprecise counters cannot satisfy a work floor', () => {
  const unsafe = String(Number.MAX_SAFE_INTEGER + 1)
  const overflow = '9'.repeat(400)
  for (const field of ['pass', 'fail', 'skipped']) {
    for (const value of ['-1', '0.5', 'NaN', 'Infinity', '', unsafe, overflow]) {
      const output = summary(100).replace(new RegExp(`(# ${field} )\\d+`), `$1${value}`)
      assert.match(judgeTestSummary(output, { ...options, allowSkipped: true }).problem, /could not read/)
    }
  }
})
