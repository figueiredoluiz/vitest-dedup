// Tests for the corpus evaluator's measurement. Every classification is driven with a fabricated
// observation, and each status has a neighbour one edit away so a matcher that always says
// "satisfied" (or never does) fails here rather than reading as a clean corpus.
import assert from 'node:assert/strict'

import test from 'node:test'

import { buildRecallLabels } from './corpus-labels.mjs'
import { buildReport, buildRuleTable, classifyEligibility, DEFAULT_OFF_RULES, measurementProblems, disabledRules, ratio, renderText } from './corpus-evaluation.mjs'

import { reason, finding, testRecord, makeCase, stream, observation, evaluate, statusOf, evaluateAll } from '../../../npm/test/support/corpus-evaluation.mjs'

test('a zero denominator is no data, never a percentage', () => {
  assert.equal(ratio(0, 0), null)
  assert.equal(ratio(0, 4), 0)
  assert.equal(ratio(3, 4), 0.75)
})

test('an expected finding is satisfied by exactly one match, missing by none, ambiguous by two', () => {
  const testCase = makeCase()
  assert.equal(statusOf(evaluate(testCase), 'c#1'), 'satisfied')
  const none = observation({
    records: stream(),
  })
  assert.equal(statusOf(evaluate(testCase, none), 'c#1'), 'missing')
  const twice = observation({
    records: stream([finding(), finding()]),
  })
  assert.equal(statusOf(evaluate(testCase, twice), 'c#1'), 'ambiguous')
  const otherSeverity = observation({
    records: stream([finding({ severity: 'warning' })]),
  })
  assert.equal(statusOf(evaluate(testCase, otherSeverity), 'c#1'), 'missing', 'a matcher that ignored severity would satisfy this')
})

test('a baselined finding does not count', () => {
  const obs = observation({
    records: stream([finding({ baselined: true })]),
  })
  assert.equal(statusOf(evaluate(makeCase(), obs), 'c#1'), 'missing')
})

test('an expected absence is held until a finding of that shape appears', () => {
  const testCase = makeCase()
  assert.equal(statusOf(evaluate(testCase), 'c#2'), 'held')
  const present = observation({
    records: stream([finding(), finding({ rule: 'duplicate-test-name', severity: 'warning' })]),
  })
  const evaluated = evaluate(testCase, present)
  assert.equal(statusOf(evaluated, 'c#2'), 'violated')
  assert.equal(evaluated.unclaimed.length, 0, 'the forbidden finding is one violation, not also an unlabelled one')
})

test('known misses and known false positives keep or lose their label', () => {
  const miss = { id: 'm', reason, rule: 'near-duplicate-test', severity: 'warning', titles: ['a', 'b'] }
  const falsePositive = { id: 'f', reason, rule: 'duplicate-test-name', severity: 'warning', titles: ['a', 'b'], expectCount: 2 }
  const testCase = makeCase({ knownMisses: [miss], knownFalsePositives: [falsePositive] })
  const records = (extra) => stream([finding(), ...extra])
  const fp = () => finding({ rule: 'duplicate-test-name', severity: 'warning' })

  const kept = evaluate(testCase, observation({ records: records([fp(), fp()]) }))
  assert.equal(statusOf(kept, 'c#3'), 'still-missed')
  assert.equal(statusOf(kept, 'c#4'), 'still-reported')
  assert.equal(kept.unclaimed.length, 0, 'findings a known false positive owns are classified')
  assert.equal(statusOf(kept, 'c#2'), 'held', 'the absence excuses what the false positive owns')

  const fixed = evaluate(testCase, observation({ records: records([]) }))
  assert.equal(statusOf(fixed, 'c#4'), 'no-longer-reported')

  const wrongCount = evaluate(testCase, observation({ records: records([fp()]) }))
  assert.equal(statusOf(wrongCount, 'c#4'), 'count-mismatch')
  assert.equal(statusOf(wrongCount, 'c#2'), 'violated', 'a miscounted false positive owns nothing, so the forbidden finding stands')

  const nowReported = evaluate(testCase, observation({ records: records([finding({ rule: 'near-duplicate-test', severity: 'warning' }), fp(), fp()]) }))
  assert.equal(statusOf(nowReported, 'c#3'), 'now-reported')
  assert.equal(nowReported.unclaimed.length, 0, 'the fixed miss is one violation, not two')
})

test('extraction facts compare against the case labels', () => {
  assert.equal(evaluate(makeCase()).extraction.matches, true)
  assert.equal(evaluate(makeCase({ expectedTests: 3 })).extraction.matches, false)
  assert.equal(evaluate(makeCase({ expectedIncomplete: true })).extraction.matches, false)
  assert.equal(evaluate(makeCase({ expectedUnresolved: 1 })).extraction.matches, false)
  assert.equal(evaluate(makeCase({ expectedUnresolved: 0 })).extraction.matches, true)
})

test('eligibility distinguishes compared, not compared and unresolved', () => {
  const byTitle = { titles: ['a', 'b'], locations: null }
  const records = [testRecord(), testRecord({ path: 'a.test.ts', line: 7, title: 'b', alpha: 'y', modifierKey: 'z' })]
  assert.deepEqual(classifyEligibility(byTitle, records), { eligibility: 'eligible', differs: ['alpha', 'modifierKey'] })

  const same = [testRecord(), testRecord({ path: 'a.test.ts', line: 7, title: 'b' })]
  assert.deepEqual(classifyEligibility(byTitle, same), { eligibility: 'eligible', differs: [] })

  for (const patch of [{ comparable: false }, { trivial: true }]) {
    const set = [testRecord(), testRecord({ path: 'a.test.ts', line: 7, title: 'b', ...patch })]
    assert.equal(classifyEligibility(byTitle, set).eligibility, 'not-compared', JSON.stringify(patch))
  }

  assert.equal(classifyEligibility(byTitle, [testRecord()]).eligibility, 'unresolved', 'one participant missing')
  const twin = [testRecord(), testRecord({ path: 'a.test.ts', line: 7, title: 'a' }), testRecord({ path: 'c.test.ts', title: 'b' })]
  assert.equal(classifyEligibility(byTitle, twin).eligibility, 'unresolved', 'a title matching two records is ambiguous')
  assert.equal(
    classifyEligibility({ titles: ['a', 'suite > a'], locations: null }, [testRecord()]).eligibility,
    'unresolved',
    'two names answered by one record are not two participants',
  )
})

test('a trivial body takes a test out of comparison except for the rule that compares titles', () => {
  const records = [testRecord({ trivial: true }), testRecord({ path: 'a.test.ts', line: 7, title: 'b' })]
  const claim = (rule) => ({ rule, titles: ['a', 'b'], locations: null })
  assert.equal(classifyEligibility(claim('duplicate-test'), records).eligibility, 'not-compared')
  assert.equal(classifyEligibility(claim('duplicate-test-name'), records).eligibility, 'eligible')
})

test('eligibility resolves by location, by repeated title and by suite-qualified title', () => {
  const records = [testRecord(), testRecord({ path: 'a.test.ts', line: 7, title: 'b', alpha: 'y' })]
  const byLocation = { titles: null, locations: ['a.test.ts:3', 'a.test.ts:7'] }
  assert.equal(classifyEligibility(byLocation, records).eligibility, 'eligible')
  assert.equal(classifyEligibility({ titles: null, locations: ['a.test.ts:3', 'z.test.ts:9'] }, records).eligibility, 'unresolved')

  const twins = [testRecord({ title: 'dup' }), testRecord({ path: 'a.test.ts', line: 7, title: 'dup' })]
  assert.equal(classifyEligibility({ titles: ['dup', 'dup'], locations: null }, twins).eligibility, 'eligible')
  assert.equal(classifyEligibility({ titles: ['dup', 'dup'], locations: null }, [twins[0]]).eligibility, 'unresolved')

  // Record titles already carry the suite path, so only the full title names a test.
  const nested = [testRecord({ title: 'suite > a' }), testRecord({ path: 'a.test.ts', line: 7, title: 'suite > b' })]
  assert.equal(classifyEligibility({ titles: ['suite > a', 'suite > b'], locations: null }, nested).eligibility, 'eligible')
  assert.equal(classifyEligibility({ titles: ['suite > a', 'suite > b'], locations: null }, records).eligibility, 'unresolved')
  const outer = [...records, testRecord({ path: 'c.test.ts', title: 'a' })]
  assert.equal(classifyEligibility({ titles: ['a', 'b'], locations: null }, outer).eligibility, 'unresolved', 'a second test titled a is ambiguous')
})

test('a hook record carries no comparable flag and is still resolvable', () => {
  const hooks = [
    { type: 'hook', kind: 'beforeEach', path: 'a.test.ts', line: 2, trivial: false, alpha: 'x', structural: 'x', behavior: 'x' },
    { type: 'hook', kind: 'beforeEach', path: 'a.test.ts', line: 6, trivial: false, alpha: 'x', structural: 'x', behavior: 'x' },
  ]
  const claim = { rule: 'redundant-hook', titles: ['beforeEach', 'beforeEach'], locations: null }
  assert.equal(classifyEligibility(claim, hooks).eligibility, 'eligible')
  assert.equal(classifyEligibility({ ...claim, rule: 'duplicate-test' }, hooks).eligibility, 'unresolved', 'a hook is not a test')
  const unjudged = [...hooks, testRecord({ path: 'a.test.ts', comparable: false })]
  assert.equal(classifyEligibility(claim, unjudged).eligibility, 'unresolved', 'which tests a hook governs is not in the stream')
  const elsewhere = [...hooks, testRecord({ path: 'z.test.ts', comparable: false })]
  assert.equal(classifyEligibility(claim, elsewhere).eligibility, 'unresolved', 'an imported runner\'s hooks belong to its callers')
  const sound = [...hooks, testRecord({ path: 'z.test.ts' })]
  assert.equal(classifyEligibility(claim, sound).eligibility, 'eligible')
})

test('a record without comparison keys is refused rather than read as equal keys', () => {
  const noKeys = (record) => observation({ records: [record, testRecord({ path: 'a.test.ts', line: 7, title: 'b' }), { type: 'summary', testsAnalyzed: 2 }] })
  assert.throws(() => evaluate(makeCase(), noKeys(testRecord({ alpha: undefined, behavior: '' }))), /lacks `alpha`, `behavior`/)
  assert.throws(() => evaluate(makeCase(), noKeys(testRecord({ modifierKey: undefined }))), /lacks `modifierKey`/)
  const hook = { type: 'hook', kind: 'beforeEach', path: 'a.test.ts', line: 2, trivial: false, alpha: 'x', structural: 'x' }
  assert.throws(
    () => evaluate(makeCase(), observation({ records: [hook, { type: 'summary', testsAnalyzed: 0 }] })),
    /hook record lacks `behavior`/,
  )
})

test('a claim naming one participant is not a pair and stays unresolved', () => {
  assert.equal(classifyEligibility({ rule: 'duplicate-test', titles: ['a'], locations: null }, [testRecord()]).eligibility, 'unresolved')
  assert.equal(classifyEligibility({ rule: 'duplicate-test', titles: null, locations: ['a.test.ts:3'] }, [testRecord()]).eligibility, 'unresolved')
})

test('a pair with equal keys is counted apart from one whose keys differ', () => {
  const near = { expectedAbsent: [{ rule: 'near-duplicate-test', titles: ['a', 'b'] }] }
  const cases = [makeCase({ name: 'same', ...near }), makeCase({ name: 'apart', ...near })]
  const { labels, evaluated } = evaluateAll(cases, [observation({ records: stream([finding()]) }), observation()])
  const row = buildRuleTable(evaluated).find((r) => r.rule === 'near-duplicate-test')
  assert.equal(row.expectedAbsent.eligible, 2)
  assert.equal(row.expectedAbsent.eligibleEqualKeys, 1)
  assert.match(renderText(buildReport({ binary: 'b', root: 'r', labels, cases: evaluated })).join('\n'), /eligible 2 \(1 with equal keys\)/)
})

test('the title-only rule is judged by titles, not by body fingerprints', () => {
  const claim = (titles) => ({ rule: 'duplicate-test-name', titles, locations: null })
  const records = [testRecord({ title: 'a' }), testRecord({ line: 7, title: 'b' })]
  assert.deepEqual(classifyEligibility(claim(['a', 'b']), records), { eligibility: 'eligible', differs: ['title'] })
  const same = [testRecord({ title: 'a' }), testRecord({ line: 7, title: 'a', alpha: 'y' })]
  assert.deepEqual(classifyEligibility(claim(['a', 'a']), same), { eligibility: 'eligible', differs: [] })
})

test('table rows are keyed by title as well as body', () => {
  const claim = { rule: 'duplicate-each-row', titles: ['row 1', 'row 2'], locations: null }
  const rows = [testRecord({ title: 'row 1' }), testRecord({ line: 7, title: 'row 2' })]
  assert.deepEqual(classifyEligibility(claim, rows), { eligibility: 'eligible', differs: ['title'] })
  const same = [testRecord({ title: 'row 1' }), testRecord({ line: 7, title: 'row 1' })]
  assert.deepEqual(classifyEligibility({ ...claim, titles: ['row 1', 'row 1'] }, same), { eligibility: 'eligible', differs: [] })
})

test('the manifest baselines for known entries are checked against the labelled populations', () => {
  const reason = 'r'.repeat(40)
  const miss = { id: 'm', reason, rule: 'near-duplicate-test', severity: 'warning', titles: ['a', 'b'] }
  const withMiss = makeCase({ knownMisses: [miss] })
  const base = { schemaVersion: 1, knownMissBaseline: 1, knownFalsePositiveBaseline: 0 }
  const labels = buildRecallLabels({ ...base, cases: [withMiss] })
  const { evaluated } = evaluateAll([withMiss], [observation()])
  assert.deepEqual(measurementProblems(labels, evaluated), [])
  const dropped = buildRecallLabels({ ...base, cases: [makeCase()] })
  assert.match(measurementProblems(dropped, evaluateAll([makeCase()], [observation()]).evaluated).join('\n'), /0 known misses labelled against a declared baseline of 1/)
  const extra = { ...labels, knownFalsePositiveBaseline: 1 }
  assert.match(measurementProblems(extra, evaluated).join('\n'), /0 known false positives labelled against a declared baseline of 1/)
  for (const bad of ['1', -1, 1.5]) {
    assert.throws(() => buildRecallLabels({ schemaVersion: 1, knownMissBaseline: bad, cases: [makeCase()] }), /`knownMissBaseline` must be a non-negative integer/)
  }
})

test('arguments that switch a rule off are read in both spellings, the last setting winning', () => {
  assert.deepEqual([...disabledRules(['--rule', 'near-duplicate-test=off'])].sort(), ['near-duplicate-test', 'subsumed-test'])
  assert.deepEqual([...disabledRules(['--rule=duplicate-test=off', '--min-lines', '3'])].sort(), ['duplicate-test', 'subsumed-test'])
  assert.deepEqual([...disabledRules(['--rule', 'duplicate-test=off', '--rule', 'duplicate-test=warning'])], ['subsumed-test'])
  assert.deepEqual([...disabledRules(['--rule', 'duplicate-test=warning', '--rule'])], ['subsumed-test'])
  assert.deepEqual([...disabledRules([])], DEFAULT_OFF_RULES, 'a rule that defaults to off is off until a case enables it')
  assert.deepEqual([...disabledRules(['--rule', 'subsumed-test=warning'])], [])
})
