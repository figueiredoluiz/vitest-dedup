import assert from 'node:assert/strict'
import { mkdtempSync, readFileSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import test from 'node:test'
import { fileURLToPath } from 'node:url'
import { EXPECTATION_GROUPS, blindRecallFiles, buildRecallLabels, readRecallManifest, summarizeLabels } from './corpus-labels.mjs'
import { makeCase, manifestOf, problemsOf } from '../../../npm/test/support/recall-labels.mjs'

const REAL_ROOT = join(dirname(fileURLToPath(import.meta.url)), '..', '..', '..', 'fixtures', 'recall')

test('mixed-rule coverage entries resolve to a declared case', () => {
  const base = manifestOf(
    makeCase('c', {
      expectedFindings: [
        { rule: 'duplicate-test', severity: 'error', titles: ['a', 'b'] },
        { rule: 'duplicate-test-name', severity: 'warning', titles: ['a', 'b'] },
      ],
      expectedAbsent: [],
    }),
  )
  const cannot = 'never share a participant at all'
  const ok = buildRecallLabels({
    ...base,
    mixedRuleCoverage: [
      { pair: ['duplicate-test', 'duplicate-test-name'], case: 'c' },
      { pair: ['duplicate-test', 'duplicate-suite'], cannotCoOccur: cannot },
    ],
  })
  assert.deepEqual(ok.controls, [
    { pair: ['duplicate-test', 'duplicate-test-name'], caseName: 'c', cannotCoOccur: null },
    { pair: ['duplicate-test', 'duplicate-suite'], caseName: null, cannotCoOccur: cannot },
  ])
  const gone = { ...base, mixedRuleCoverage: [{ pair: ['duplicate-test', 'duplicate-test-name'], case: 'gone' }] }
  assert.match(problemsOf(gone), /names case "gone"/)
  const short = { ...base, mixedRuleCoverage: [{ pair: ['duplicate-test'], case: 'c' }] }
  assert.match(problemsOf(short), /exactly two rules/)
  assert.deepEqual(buildRecallLabels(base).controls, [])
})

/** One covering case with two independent rule identities for mixed-control checks. */
function mixedFixture() {
  const covering = makeCase('c', {
    expectedFindings: [
      { rule: 'duplicate-test', severity: 'error', titles: ['a', 'b'] },
      { rule: 'duplicate-test-name', severity: 'warning', titles: ['a', 'b'] },
    ],
    expectedAbsent: [],
  })
  const base = manifestOf(covering)
  const pair = ['duplicate-test', 'duplicate-test-name']
  const cannot = 'never share a participant at all'
  const withControls = (...mixedRuleCoverage) => ({ ...base, mixedRuleCoverage })
  return { base, pair, cannot, withControls }

}

test('a malformed mixed-rule control is refused, as the recall gate refuses it', () => {
  const { base, pair, cannot, withControls } = mixedFixture()

  // A misspelled key leaves neither `case` nor `cannotCoOccur`; naming both is as bad.
  assert.match(problemsOf(withControls({ pair, csae: 'c' })), /exactly one of `case`/)
  assert.match(problemsOf(withControls({ pair, case: 'c', cannotCoOccur: cannot })), /exactly one of `case`/)
  assert.match(problemsOf(withControls({ pair, cannotCoOccur: 'too short' })), /reason of 20\+ characters/)
  assert.match(problemsOf(withControls({ pair, case: '' })), /must name a declared case/)
  // A valid field next to a malformed second one is refused, not returned with both.
  assert.match(problemsOf(withControls({ pair, case: 'c', cannotCoOccur: 'too short' })), /exactly one of `case`/)
  assert.match(problemsOf(withControls({ pair, cannotCoOccur: cannot, case: '' })), /exactly one of `case`/)

  // The inventory itself must be an array.
  assert.match(problemsOf({ ...base, mixedRuleCoverage: null }), /mixedRuleCoverage: must be an array/)
  // A covering case whose own findings are malformed is reported, not crashed on.
  const broken = manifestOf(makeCase('c', { expectedFindings: {} }))
  assert.match(
    problemsOf({ ...broken, mixedRuleCoverage: [{ pair, case: 'c' }] }),
    /recall label problem\(s\)[\s\S]*`expectedFindings` must be an array[\s\S]*include no .duplicate-test. finding/,
  )
  assert.match(problemsOf({ ...base, mixedRuleCoverage: { pair } }), /mixedRuleCoverage: must be an array/)

})

test('mixed-rule pair identity and coverage require two actual rules', () => {
  const { base, pair, cannot, withControls } = mixedFixture()

  // Both members must be distinct rules the analyzer implements.
  assert.match(problemsOf(withControls({ pair: ['duplicate-test', 'no-such-rule'], case: 'c' })), /distinct rules/)
  assert.match(problemsOf(withControls({ pair: ['duplicate-test', 'duplicate-test'], case: 'c' })), /distinct rules/)

  // A pair is recorded once, whichever way round it is written.
  assert.match(
    problemsOf(withControls({ pair, case: 'c' }, { pair: [...pair].reverse(), cannotCoOccur: cannot })),
    /recorded more than once/,
  )

  // Coverage means both rules fire in the named case.
  const oneRule = manifestOf(makeCase('c'))
  assert.match(
    problemsOf({ ...oneRule, mixedRuleCoverage: [{ pair, case: 'c' }] }),
    /include no .duplicate-test-name. finding/,
  )

  // Controls: the same entries written correctly are returned, in either pair order.
  const ok = buildRecallLabels(
    withControls({ pair, case: 'c' }, { pair: ['duplicate-test', 'duplicate-suite'], cannotCoOccur: cannot }),
  )
  assert.equal(ok.controls.length, 2)
  assert.doesNotThrow(() => buildRecallLabels(withControls({ pair: [...pair].reverse(), case: 'c' })))
})

test('every problem is reported together, not just the first', () => {
  const message = problemsOf(manifestOf(makeCase('a', { origin: 'x' }), makeCase('b', { verdict: 'x' })))
  assert.match(message, /^2 recall label problem\(s\):/)
  assert.match(message, /case a/)
  assert.match(message, /case b/)
})

test('summarizeLabels counts every kind and pending case', () => {
  const summary = summarizeLabels(
    buildRecallLabels(manifestOf(makeCase('a'), makeCase('b', { pending: 'p'.repeat(20) }))),
  )
  assert.deepEqual(summary, {
    cases: 2,
    expectations: 4,
    pendingCases: 1,
    byKind: { 'expected-finding': 2, 'expected-absent': 2, 'known-miss': 0, 'known-false-positive': 0 },
  })
  assert.deepEqual(
    Object.keys(summary.byKind),
    EXPECTATION_GROUPS.map((group) => group.kind),
  )
})

test('a recall case declares its own blind files, each inside the case', () => {
  const cases = [
    { path: 'a', blindUnderCurrent: ['run.test.ts', 'other.test.ts'] },
    { path: 'b' },
  ]
  assert.deepEqual(blindRecallFiles({ cases }), ['recall/a/run.test.ts', 'recall/a/other.test.ts'])
  for (const blind of [[], 'run.test.ts', [1], ['../escape.test.ts'], ['/abs.test.ts']]) {
    assert.throws(() => blindRecallFiles({ cases: [{ path: 'a', blindUnderCurrent: blind }] }), /blindUnderCurrent/)
  }
})

test('the real recall manifest labels to the populations the recall gate counts', () => {
  const result = readRecallManifest(REAL_ROOT)
  const summary = summarizeLabels(result)
  // Against the manifest itself, so a generator that drops a case cannot hide above the floors.
  const manifest = JSON.parse(readFileSync(join(REAL_ROOT, 'manifest.json'), 'utf8'))
  assert.equal(summary.cases, manifest.cases.length)
  assert.equal(summary.byKind['expected-finding'], manifest.cases.flatMap((c) => c.expectedFindings).length)
  assert.equal(summary.byKind['expected-absent'], manifest.cases.flatMap((c) => c.expectedAbsent).length)
  assert.equal(result.controls.length, manifest.mixedRuleCoverage.length)
  // Floors: a gate that measured less must fail, and adding a case must not edit this test.
  assert.ok(summary.cases >= manifest.minimumCases, `${summary.cases} cases`)
  assert.equal(summary.byKind['known-miss'], manifest.cases.flatMap(c => c.knownMisses ?? []).length)
  assert.equal(summary.byKind['known-false-positive'], manifest.cases.flatMap(c => c.knownFalsePositives ?? []).length)
  assert.equal(summary.pendingCases, manifest.cases.filter(c => c.pending).length)
  assert.equal(new Set(result.expectations.map((e) => e.id)).size, summary.expectations)
  assert.deepEqual(result.cases.map(c => [c.name, c.origin, c.verdict]), manifest.cases.map(c => [c.name, c.origin, c.verdict]))
})

test('readRecallManifest rejects an unsupported schema version and an empty manifest', () => {
  const root = mkdtempSync(join(tmpdir(), 'labels-'))
  const write = (manifest) => writeFileSync(join(root, 'manifest.json'), JSON.stringify(manifest))
  write({ schemaVersion: 2, cases: [makeCase('c')] })
  assert.throws(() => readRecallManifest(root), /schemaVersion/)
  write({ schemaVersion: 1, cases: [] })
  assert.throws(() => readRecallManifest(root), /no cases/)
  write({ schemaVersion: 1, cases: [makeCase('c')] })
  assert.equal(readRecallManifest(root).cases.length, 1)
})
