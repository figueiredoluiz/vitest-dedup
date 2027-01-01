// Tests for the corpus evaluator's measurement. Every classification is driven with a fabricated
// observation, and each status has a neighbour one edit away so a matcher that always says
// "satisfied" (or never does) fails here rather than reading as a clean corpus.
import assert from 'node:assert/strict'
import test from 'node:test'

import { buildRecallLabels } from './corpus-labels.mjs'
import { buildRuleTable, classifyEligibility, measurementProblems } from './corpus-evaluation.mjs'

import { reason, finding, testRecord, makeCase, stream, observation, evaluate, evaluateAll } from '../../../npm/test/support/corpus-evaluation.mjs'

test('a trivial hook is a definite exclusion even when a test elsewhere was set aside', () => {
  const hook = (line, trivial) => ({ type: 'hook', kind: 'beforeEach', path: 'a.test.ts', line, trivial, alpha: 'x', structural: 'x', behavior: 'x' })
  const claim = { rule: 'redundant-hook', titles: null, locations: ['a.test.ts:2', 'a.test.ts:4'] }
  const aside = testRecord({ path: 'z.test.ts', comparable: false })
  assert.equal(classifyEligibility(claim, [hook(2, true), hook(4, false), aside]).eligibility, 'not-compared')
  assert.equal(classifyEligibility(claim, [hook(2, false), hook(4, false), aside]).eligibility, 'unresolved')
})

test('a silence from a rule the case switches off was never compared', () => {
  const records = [testRecord(), testRecord({ path: 'a.test.ts', line: 7, title: 'b', alpha: 'y' })]
  const claim = { rule: 'near-duplicate-test', titles: ['a', 'b'], locations: null }
  assert.equal(classifyEligibility(claim, records).eligibility, 'eligible')
  assert.equal(classifyEligibility(claim, records, new Set(['near-duplicate-test'])).eligibility, 'not-compared')
  assert.equal(classifyEligibility(claim, records, new Set(['duplicate-test'])).eligibility, 'eligible')
  const off = evaluate(makeCase({ arguments: ['--rule', 'duplicate-test-name=off'] }))
  assert.equal(off.expectations.find((o) => o.kind === 'expected-absent').eligibility, 'not-compared')
})

test('a pair spanning two registering files is never compared, except by the rule that spans files', () => {
  const across = [testRecord(), testRecord({ path: 'b.test.ts', title: 'b', alpha: 'y' })]
  const claim = (rule) => ({ rule, titles: ['a', 'b'], locations: null })
  assert.equal(classifyEligibility(claim('subsumed-test'), across).eligibility, 'not-compared')
  assert.equal(classifyEligibility(claim('cross-file-duplicate'), across).eligibility, 'eligible')
  const viaRunner = [testRecord({ registrationFile: 'one.test.ts' }), testRecord({ path: 'b.test.ts', title: 'b', registrationFile: 'one.test.ts' })]
  assert.equal(classifyEligibility(claim('duplicate-test'), viaRunner).eligibility, 'eligible', 'the registering file decides, not the declaring one')
})

test('hooks registered by different files are never paired', () => {
  const hook = (path, line) => ({ type: 'hook', kind: 'beforeEach', path, line, trivial: false, alpha: 'x', structural: 'x', behavior: 'x' })
  const claim = { rule: 'redundant-hook', titles: null, locations: ['a.test.ts:2', 'b.test.ts:2'] }
  assert.equal(classifyEligibility(claim, [hook('a.test.ts', 2), hook('b.test.ts', 2)]).eligibility, 'unresolved', 'a helper can place hooks of two files in one chain')
  assert.equal(classifyEligibility(claim, [hook('a.test.ts', 2), hook('a.test.ts', 4)]).eligibility, 'unresolved', 'no hook at b.test.ts:2')
})

test('a label set smaller than the manifest declares is refused', () => {
  const { labels, evaluated } = evaluateAll([makeCase()], [observation()])
  assert.deepEqual(measurementProblems({ ...labels, minimumCases: 1 }, evaluated), [])
  assert.match(measurementProblems({ ...labels, minimumCases: 2 }, evaluated)[0], /1 labelled case\(s\) against a declared floor of 2/)
  assert.equal(buildRecallLabels({ schemaVersion: 1, minimumCases: 4, cases: [makeCase()] }).minimumCases, 4)
  assert.equal(buildRecallLabels({ schemaVersion: 1, cases: [makeCase()] }).minimumCases, null)
  for (const bad of ['2', 2.5, 0, -1]) {
    assert.throws(() => buildRecallLabels({ schemaVersion: 1, minimumCases: bad, cases: [makeCase()] }), /`minimumCases` must be a positive integer/, String(bad))
  }
})

test('titles that locations alone would satisfy must still account for the records found', () => {
  const twice = [testRecord({ line: 3 }), testRecord({ line: 7 })]
  const claim = { titles: ['a', 'b'], locations: ['a.test.ts:3', 'a.test.ts:7'] }
  assert.equal(classifyEligibility(claim, twice).eligibility, 'unresolved', 'no participant is named b')
  const named = [testRecord({ line: 3 }), testRecord({ line: 7, title: 'b' })]
  assert.equal(classifyEligibility(claim, named).eligibility, 'eligible')
})

test('a case that analyzed no test at all measured nothing and fails the evaluation', () => {
  const none = observation({ records: [{ type: 'summary', testsAnalyzed: 0 }], summary: { type: 'summary', testsAnalyzed: 0, recordCount: 0, incomplete: false } })
  assert.throws(() => evaluate(makeCase(), none), /analyzed zero tests/)
  const held = evaluate(makeCase({ pending: 'waits on a named defect in the extractor' }), none)
  assert.equal(held.extraction.matches, false, 'a pending case may hold zero tests and is reported, not fatal')
})

test('a summary without a boolean incomplete flag, or with a non-integer unresolved count, is refused', () => {
  const summary = (patch) => ({ type: 'summary', testsAnalyzed: 2, recordCount: 1, incomplete: false, ...patch })
  assert.throws(() => evaluate(makeCase(), observation({ summary: summary({ incomplete: undefined }) })), /boolean `incomplete`/)
  assert.throws(() => evaluate(makeCase(), observation({ summary: summary({ incomplete: 'false' }) })), /boolean `incomplete`/)
  assert.throws(() => evaluate(makeCase(), observation({ summary: summary({ unresolvedTests: '0' }) })), /unresolvedTests/)
  assert.throws(() => evaluate(makeCase(), observation({ summary: summary({ unresolvedTests: -1 }) })), /non-negative integer/)
})

test('titles pick the participants out of several tests at one location, and hook kinds are compared', () => {
  const crowded = [
    testRecord({ path: 'same.test.ts', line: 1, title: 'a' }),
    testRecord({ path: 'same.test.ts', line: 1, title: 'b', alpha: 'y' }),
    testRecord({ path: 'same.test.ts', line: 1, title: 'c' }),
  ]
  const claim = { titles: ['a', 'b'], locations: ['same.test.ts:1', 'same.test.ts:1'] }
  assert.deepEqual(classifyEligibility(claim, crowded), { eligibility: 'eligible', differs: ['alpha'] })
  assert.equal(classifyEligibility({ ...claim, titles: null }, crowded).eligibility, 'unresolved')

  const hook = (kind, line) => ({ type: 'hook', kind, path: 'a.test.ts', line, trivial: false, alpha: 'x', structural: 'x', behavior: 'x' })
  const hookClaim = { rule: 'redundant-hook', titles: null, locations: ['a.test.ts:2', 'a.test.ts:4'] }
  assert.deepEqual(
    classifyEligibility(hookClaim, [hook('beforeAll', 2), hook('beforeEach', 4)]),
    { eligibility: 'eligible', differs: ['kind'] },
  )
  assert.deepEqual(classifyEligibility(hookClaim, [hook('beforeEach', 2), hook('beforeEach', 4)]), { eligibility: 'eligible', differs: [] })
})

test('a test or hook record without its identity is refused', () => {
  const plain = (record) => observation({ records: [record, testRecord({ path: 'a.test.ts', line: 7, title: 'b' }), { type: 'summary', testsAnalyzed: 2 }] })
  assert.throws(() => evaluate(makeCase(), plain(testRecord({ title: undefined }))), /test record needs a string `title`/)
  const hook = { type: 'hook', path: 'a.test.ts', line: 2, trivial: false, alpha: 'x', structural: 'x', behavior: 'x' }
  assert.throws(() => evaluate(makeCase(), plain(hook)), /hook record needs a string `kind`/)
})

test('one finding that an expected finding and a known false positive both claim is shared', () => {
  const falsePositive = { id: 'f', reason, rule: 'duplicate-test', severity: 'error', locations: ['a.test.ts:3', 'b.test.ts:3'] }
  const evaluated = evaluate(makeCase({ knownFalsePositives: [falsePositive] }))
  assert.deepEqual(evaluated.expectations.map((o) => o.status), ['shared', 'held', 'still-reported'])
})

test('a finding stream shorter than the summary says is refused, and so is a non-boolean baseline flag', () => {
  const short = observation({ records: stream(), summary: { type: 'summary', testsAnalyzed: 2, incomplete: false, recordCount: 1 } })
  assert.throws(() => evaluate(makeCase(), short), /counts 1 finding\(s\) but 0 `finding` record/)
  assert.throws(
    () => evaluate(makeCase(), observation({ records: stream([finding({ baselined: 'false' })]) })),
    /`baselined` must be a boolean/,
  )
})

test('a suite claim has no record to resolve, and a test claim does not resolve against hooks or suites', () => {
  const records = [testRecord(), testRecord({ path: 'a.test.ts', line: 7, title: 'b' })]
  assert.equal(classifyEligibility({ rule: 'duplicate-suite', titles: ['a', 'b'], locations: null }, records).eligibility, 'unresolved')
  assert.equal(classifyEligibility({ rule: 'duplicate-test', titles: ['a', 'b'], locations: null }, records).eligibility, 'eligible')
})

test('a partial stream of test records is refused', () => {
  const partial = observation({ records: stream().slice(1) })
  assert.throws(() => evaluate(makeCase(), partial), /2 test\(s\) analyzed but 1 `test` record/)
})

test('one finding satisfying two expected findings is shared, not two satisfactions', () => {
  const twice = makeCase({
    expectedFindings: [
      { rule: 'duplicate-test', severity: 'error', titles: ['a', 'b'] },
      { rule: 'duplicate-test', severity: 'error', locations: ['a.test.ts:3', 'b.test.ts:3'] },
    ],
  })
  const evaluated = evaluate(twice)
  assert.deepEqual(evaluated.expectations.map((o) => o.status), ['shared', 'shared', 'held'])
  const { evaluated: all } = evaluateAll([twice], [observation()])
  assert.equal(buildRuleTable(all).find((r) => r.rule === 'duplicate-test').violations, 2)
})

test('evidence that cannot be scored is an error, not a miss', () => {
  const testCase = makeCase()
  assert.throws(() => evaluate(testCase, observation({ directoryPresent: false })), /directory is missing/)
  assert.throws(() => evaluate(testCase, observation({ sourceFiles: [] })), /no analyzable source/)
  assert.throws(() => evaluate(testCase, observation({ summary: null })), /no summary/)
  assert.throws(
    () => evaluate(testCase, observation({ summary: { type: 'summary', testsAnalyzed: '2' } })),
    /testsAnalyzed/,
  )
  assert.throws(
    () => evaluate(testCase, observation({ records: [finding({ titles: 'a' }), { type: 'summary', testsAnalyzed: 2 }] })),
    /titles/,
  )
  assert.throws(
    () => evaluate(testCase, observation({ records: [finding({ rule: undefined }), { type: 'summary', testsAnalyzed: 2 }] })),
    /rule/,
  )
  for (const patch of [{ severity: '' }, { severity: 'critical' }, { rule: 'invented-rule' }]) {
    assert.throws(
      () => evaluate(testCase, observation({ records: [finding(patch), { type: 'summary', testsAnalyzed: 2 }] })),
      /known `rule` and a `severity`/,
      JSON.stringify(patch),
    )
  }
  assert.throws(
    () => evaluate(testCase, observation({ records: [finding({ locations: [{ path: 'a' }] }), { type: 'summary', testsAnalyzed: 2 }] })),
    /locations/,
  )
  assert.throws(
    () => evaluate(testCase, observation({ records: [testRecord({ comparable: 'yes' }), { type: 'summary', testsAnalyzed: 2 }] })),
    /comparable/,
  )
  assert.throws(
    () => evaluate(testCase, observation({ records: [null, { type: 'summary', testsAnalyzed: 2 }] })),
    /typed object/,
  )
  assert.throws(
    () => evaluate(testCase, observation({ records: [finding(), { type: 'summary', testsAnalyzed: 2 }] })),
    /--emit-test-fingerprints/,
  )
})
