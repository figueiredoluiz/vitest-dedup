import assert from 'node:assert/strict'
import test from 'node:test'
import { parseLcov } from './coverage-js-lcov.mjs'

test('JS LCOV: consumes the same closed records with LF and CRLF', () => {
  const cases = ['\n', '\r\n'].flatMap(eol => [
    { found: 0, hit: 0, percent: 0 },
    { found: 3, hit: 1, percent: 100 / 3 },
    { found: 5, hit: 5, percent: 100 },
  ].map(expected => ({ eol, expected })))
  assert.equal(cases.length, 6)
  for (const { eol, expected } of cases) {
    const lines = ['TN:ignored', 'SF:  src\\test.mjs ', 'DA:1,3', 'LF:999',
      `LF:${expected.found}`, `LH:${expected.hit}`, '  end_of_record ']
    const files = parseLcov(lines.join(eol), source => source.replaceAll('\\', '/'))
    assert.deepEqual([...files], [['src/test.mjs', expected]])
  }
})

test('JS LCOV: ignores abandoned records and keeps the last closed record for each source', () => {
  const lines = [
    'LF:9', 'end_of_record', 'SF:abandoned.mjs', 'LF:5',
    'SF:first.mjs', 'LF:1', 'LH:1', 'end_of_record',
    'SF:second.mjs', 'end_of_record',
    'SF:first.mjs', 'LF:4', 'LH:bad', 'end_of_record',
    'SF:first.mjs', 'LF:9', 'LH:9',
  ]
  const files = parseLcov(lines.join('\n'), String)
  assert.deepEqual([...files], [
    ['first.mjs', { found: 4, hit: NaN, percent: NaN }],
    ['second.mjs', { found: 0, hit: 0, percent: 0 }],
  ])
})
