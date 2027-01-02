import assert from 'node:assert/strict'
import { test } from 'node:test'

// Every parse in this file runs against the same fictional directory, so cross-file participant
// references and the extension set are exercised without touching a real fixture corpus.
import { parse, NEGATIVE, POSITIVE } from '../../../npm/test/support/fixture-directives.mjs'

test('disabled severity is retained and positive expectations reject isolation violations precisely', () => {
  const disabled = POSITIVE.map(line => line.replace('severity=error', 'severity=off'))
  const parsed = parse(disabled)
  assert.equal(parsed.error, undefined)
  assert.equal(parsed.expectations.length, 1)
  assert.equal(parsed.expectations[0].severity, 'off')
  assert.match(parse([...POSITIVE, '@vitest-dedup:isolation-violation differs in two dimensions']).error,
    /isolation-violation.*rule=none|only.*negative|only.*rule=none/)
  assert.equal(parse(POSITIVE).error, undefined)
})

test('an isolation sentinel requires a word boundary', () => {
  for (const sentinel of ['unchecked', 'unstateable', 'not-isolable']) {
    const lines = NEGATIVE.map(line => line.replace('isolates literal', `isolates ${sentinel}ness reason`))
    assert.match(parse(lines).error, /unknown.*dimension/)
    const ordinary = parse(NEGATIVE.map(line => line.replace('isolates literal', `isolates ${sentinel} reason`)))
    assert.equal(ordinary.error, undefined)
    assert.equal(ordinary.expectations[0].isolates.reason, 'reason')
  }
})

test('pending requires a reason', () => {
  const result = parse([...NEGATIVE.slice(0, 2), '@vitest-dedup:pending', ...NEGATIVE.slice(2)])
  assert.match(result.error, /requires a reason/)
})

test('pending before any expect is rejected: it marks one expectation, not the file', () => {
  const result = parse(['@vitest-dedup:extracted 2', '@vitest-dedup:pending waiting on a fix', ...NEGATIVE.slice(1)])
  assert.match(result.error, /before any @vitest-dedup:expect/)
  assert.match(result.error, /marks ONE expectation/)
})

test('a second pending line under one expectation is rejected', () => {
  const result = parse([
    ...NEGATIVE.slice(0, 2),
    '@vitest-dedup:pending waiting on a fix',
    '@vitest-dedup:pending another fix',
    ...NEGATIVE.slice(2),
  ])
  assert.match(result.error, /duplicate @vitest-dedup:pending/)
})

test('pending binds per expectation, so a live twin can sit beside a waiting pair', () => {
  const result = parse([
    '@vitest-dedup:extracted 2',
    ...NEGATIVE.slice(1),
    '@vitest-dedup:pending S5 fires today; remove when the idempotence fix lands',
    ...POSITIVE.slice(1),
  ])
  assert.equal(result.error, undefined)
  assert.equal(result.expectations[0].pending, 'S5 fires today; remove when the idempotence fix lands')
  assert.equal(result.expectations[1].pending, null)
})

// ---------------------------------------------------------------------------------------------
// not-runnable: file-level metadata
// ---------------------------------------------------------------------------------------------

test('not-runnable is file-level metadata and requires a reason', () => {
  const bare = parse(['@vitest-dedup:not-runnable', ...NEGATIVE])
  assert.match(bare.error, /requires a reason/)
  const beforeExpects = parse(['@vitest-dedup:not-runnable Vitest would refuse to run this file', ...NEGATIVE])
  assert.equal(beforeExpects.error, undefined)
  assert.equal(beforeExpects.notRunnable, 'Vitest would refuse to run this file')
})

// ---------------------------------------------------------------------------------------------
// extracted: exactly one, and an integer
// ---------------------------------------------------------------------------------------------

test('extracted must appear exactly once and be a non-negative integer', () => {
  assert.match(parse(NEGATIVE.slice(1)).error, /missing @vitest-dedup:extracted/)
  assert.match(parse([...NEGATIVE, '@vitest-dedup:extracted 3']).error, /duplicate .*extracted/)
  for (const bad of ['two', '-1', '2.5', '']) {
    const result = parse([`@vitest-dedup:extracted ${bad}`, ...NEGATIVE.slice(1)])
    assert.ok(result.error, `extracted "${bad}" must be rejected`)
    assert.match(result.error, /non-negative integer/)
  }
})
