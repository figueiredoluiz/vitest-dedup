// Tests for the corpus evaluator's measurement. Every classification is driven with a fabricated
// observation, and each status has a neighbour one edit away so a matcher that always says
// "satisfied" (or never does) fails here rather than reading as a clean corpus.
import assert from 'node:assert/strict'

import test from 'node:test'

import { buildRecallLabels } from './corpus-labels.mjs'
import { buildDistribution, buildReport, buildRuleTable, evaluateCase, measurementProblems, renderText } from './corpus-evaluation.mjs'

import { reason, finding, testRecord, makeCase, stream, observation, evaluate, evaluateAll } from '../../../npm/test/support/corpus-evaluation.mjs'

test('the rule table counts denominators, excludes pending cases and tallies violations', () => {
  const { labels, evaluated } = evaluateAll(
    [
      makeCase({ name: 'ok' }),
      makeCase({ name: 'broken', expectedTests: 5 }),
      makeCase({ name: 'held', pending: 'waits on a named defect in the extractor', expectedTests: 5 }),
    ],
    [observation(), observation(), observation()],
  )
  const rows = buildRuleTable(evaluated)
  const row = rows.find((r) => r.rule === 'duplicate-test')
  assert.equal(row.cases, 2, 'the pending case is not in the table')
  assert.deepEqual(row.expectedFindings, { satisfied: 2, total: 2 })
  assert.equal(row.extractionMismatches, 1)
  assert.equal(row.violations, 1)
  // An absence is counted under the rule it forbids, not the rule of the case that holds it.
  const named = rows.find((r) => r.rule === 'duplicate-test-name')
  assert.deepEqual(named.expectedAbsent, { held: 2, total: 2, eligible: 2, eligibleEqualKeys: 0, notCompared: 0, unresolved: 0 })
  assert.equal(named.cases, 0)
  const report = buildReport({ binary: 'b', root: 'r', labels, cases: evaluated })
  assert.equal(report.work.pendingCases, 1)
  assert.equal(report.pending[0].held, 1)
})

test('findings nobody labelled are counted against their own rule', () => {
  const obs = observation({
    records: [
      testRecord(),
      testRecord({ path: 'a.test.ts', line: 7, title: 'b' }),
      finding(),
      finding({ rule: 'redundant-hook', severity: 'warning', titles: ['x', 'y'] }),
      { type: 'summary', testsAnalyzed: 2, incomplete: false },
    ],
  })
  const { labels, evaluated } = evaluateAll([makeCase()], [obs])
  const rows = buildRuleTable(evaluated)
  assert.equal(rows.find((r) => r.rule === 'redundant-hook').unclaimedEmitted, 1)
  assert.equal(rows.find((r) => r.rule === 'duplicate-test').unclaimedEmitted, 0)
  assert.equal(rows.find((r) => r.rule === 'redundant-hook').violations, 1)
  const report = buildReport({ binary: 'owned-binary', root: 'owned-root', labels, cases: evaluated })
  assert.equal(report.violations, 1)
  const text = renderText(report).join('\n')
  assert.match(text, /contract violations: 1/)
  assert.match(text, /unclaimed redundant-hook/)
})

test('absences held split by whether the pair was eligible for comparison', () => {
  const different = observation({
    records: stream([finding()], { alpha: 'y' }),
  })
  const skipped = observation({
    records: stream([finding()], { comparable: false }),
  })
  const { evaluated } = evaluateAll([makeCase({ name: 'one' }), makeCase({ name: 'two' })], [different, skipped])
  const row = buildRuleTable(evaluated).find((r) => r.rule === 'duplicate-test-name')
  assert.deepEqual(row.expectedAbsent, { held: 2, total: 2, eligible: 1, eligibleEqualKeys: 0, notCompared: 1, unresolved: 0 })
})

test('a run that did not measure the corpus is refused, not summarized', () => {
  const { labels, evaluated } = evaluateAll([makeCase()], [observation()])
  assert.deepEqual(measurementProblems(labels, evaluated), [])
  assert.match(measurementProblems(labels, [])[0], /0 of 1 labelled case/)
  assert.match(measurementProblems({ cases: [], expectations: [] }, [])[0], /empty/)
  const dropped = [{ ...evaluated[0], expectations: [] }]
  assert.match(measurementProblems(labels, dropped).join('\n'), /0 of 2 labelled expectation/)
  const none = [{ ...evaluated[0], extraction: { ...evaluated[0].extraction, tests: 0 }, testRecords: 0 }]
  assert.match(measurementProblems(labels, none).join('\n'), /zero tests/)
  assert.match(measurementProblems(labels, none).join('\n'), /no `test` record/)
  assert.throws(() => buildReport({ binary: 'b', root: 'r', labels, cases: [] }), /did not measure the corpus/)
})

test('the distribution counts cases along each label axis', () => {
  const { labels } = evaluateAll(
    [makeCase({ name: 'p' }), makeCase({ name: 'n', role: 'negative', origin: 'real', verdict: 'reviewed' })],
    [observation(), observation()],
  )
  const out = buildDistribution(labels)
  assert.deepEqual(out.byRole, { positive: 1, negative: 1 })
  assert.deepEqual(out.byOrigin, { synthetic: 1, real: 1 })
  assert.deepEqual(out.byVerdict, { generated: 1, reviewed: 1 })
  assert.deepEqual(out.byRule, { 'duplicate-test': 2 })
  assert.deepEqual(out.byKind, { 'expected-finding': 2, 'expected-absent': 2 })
  assert.deepEqual(out.pending, { active: 2 })
})

test('the text report states violations, prints n/a for an empty population and lists pending cases', () => {
  const { labels, evaluated } = evaluateAll(
    [makeCase({ name: 'broken', expectedTests: 5 }), makeCase({ name: 'held', pending: 'waits on a named defect in the extractor', expectedTests: 5 })],
    [observation(), observation()],
  )
  const text = renderText(buildReport({ binary: './b', root: 'r', labels, cases: evaluated })).join('\n')
  assert.match(text, /contract violations: 1/)
  assert.match(text, /known misses kept {3}n\/a/)
  assert.match(text, /expected findings {3}1\/1 \(100\.0%\)/)
  assert.match(text, /broken: extraction differs from the label/)
  assert.match(text, /pending: held \(1 assertion\(s\) still failing\)/)
  assert.match(text, /byRule: duplicate-test 2/)
  const clean = renderText(buildReport({ binary: './b', root: 'r', labels: evaluateAll([makeCase()], [observation()]).labels, cases: evaluateAll([makeCase()], [observation()]).evaluated })).join('\n')
  assert.match(clean, /contract violations: 0/)
  assert.doesNotMatch(clean, /cases with violations/)
})

test('known entries are tallied per rule and a record without a location is refused', () => {
  const miss = { id: 'm', reason, rule: 'near-duplicate-test', severity: 'warning', titles: ['a', 'b'] }
  const falsePositive = { id: 'f', reason, rule: 'duplicate-test-name', severity: 'warning', titles: ['a', 'b'] }
  const testCase = makeCase({ knownMisses: [miss], knownFalsePositives: [falsePositive] })
  const records = stream([finding(), finding({ rule: 'duplicate-test-name', severity: 'warning' })])
  const { evaluated } = evaluateAll([testCase], [observation({ records })])
  const rows = buildRuleTable(evaluated)
  assert.deepEqual(rows.find((r) => r.rule === 'near-duplicate-test').knownMisses, { stillMissed: 1, total: 1 })
  assert.deepEqual(rows.find((r) => r.rule === 'duplicate-test-name').knownFalsePositives, { stillReported: 1, total: 1 })

  assert.throws(
    () => evaluate(makeCase(), observation({ records: [testRecord({ path: undefined }), { type: 'summary', testsAnalyzed: 2 }] })),
    /needs a `path` and a `line`/,
  )
})

test('an expectation kind the evaluator does not know is an error', () => {
  const labels = buildRecallLabels({ schemaVersion: 1, cases: [makeCase()] })
  const odd = [{ ...labels.expectations[0], kind: 'invented' }]
  assert.throws(() => evaluateCase(labels.cases[0], odd, observation()), /unknown expectation kind "invented"/)
})
