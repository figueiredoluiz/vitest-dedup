// Tests for the two-binary comparison. Every class is driven with fabricated evaluations, and the
// classification is pinned for each kind of expectation in both directions so a swapped pair of
// classes (a lost finding read as a gain) cannot pass.
import assert from 'node:assert/strict'
import { mkdirSync, mkdtempSync, symlinkSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'


import { binaryVersion, buildRunRecord, CHANGE_CLASSES, classifyChange, compareCase, compareCorpus, corpusDigest, excludedLine, regressedCases, renderComparison, runGit } from './corpus-comparison.mjs'

/** Good and bad status for each expectation kind. */
const STATUS = {
  'expected-finding': { good: 'satisfied', bad: 'missing' },
  'expected-absent': { good: 'held', bad: 'violated' },
  'known-miss': { good: 'now-reported', bad: 'still-missed' },
  'known-false-positive': { good: 'no-longer-reported', bad: 'still-reported' },
}

test('each kind is classed by what changed, in both directions', () => {
  const expected = {
    'expected-finding': { gained: 'newly-satisfied', lost: 'regressed' },
    'expected-absent': { gained: 'corrected', lost: 'new-forbidden' },
    'known-miss': { gained: 'newly-satisfied', lost: 'regressed' },
    'known-false-positive': { gained: 'corrected', lost: 'new-forbidden' },
  }
  for (const [kind, { good, bad }] of Object.entries(STATUS)) {
    assert.equal(classifyChange(kind, good, good), 'retained', kind)
    assert.equal(classifyChange(kind, bad, bad), 'still-unmet', kind)
    assert.equal(classifyChange(kind, bad, good), expected[kind].gained, kind)
    assert.equal(classifyChange(kind, good, bad), expected[kind].lost, kind)
  }
  assert.throws(() => classifyChange('invented', 'a', 'b'), /unknown expectation kind/)
  assert.equal(new Set(CHANGE_CLASSES).size, CHANGE_CLASSES.length)
})

/** An evaluated case with the given expectation statuses and unclaimed findings. */
function evaluated(name, statuses, unclaimed = [], extra = {}) {
  const kinds = Object.keys(STATUS)
  return {
    name,
    rule: 'duplicate-test',
    pending: null,
    unclaimed,
    extraction: { matches: true },
    expectations: statuses.map((status, index) => ({ id: `${name}#${index + 1}`, kind: kinds[index % kinds.length], rule: 'duplicate-test', status })),
    ...extra,
  }
}

const unclaimedFinding = (line) => ({ rule: 'duplicate-test', severity: 'error', titles: ['a', 'b'], locations: [`a.test.ts:${line}`] })

test('a case is compared expectation by expectation and by unclaimed findings', () => {
  const baseline = evaluated('c', ['satisfied', 'held', 'still-missed'], [unclaimedFinding(1), unclaimedFinding(2)])
  const candidate = evaluated('c', ['missing', 'held', 'now-reported'], [unclaimedFinding(2), unclaimedFinding(3)])
  const result = compareCase(candidate, { evaluated: baseline }, null)
  assert.deepEqual(result.expectations.map((o) => o.class), ['regressed', 'retained', 'newly-satisfied'])
  assert.deepEqual(result.newUnclaimed.map((f) => f.locations[0]), ['a.test.ts:3'])
  assert.deepEqual(result.goneUnclaimed.map((f) => f.locations[0]), ['a.test.ts:1'])
  assert.throws(
    () => compareCase(candidate, { evaluated: evaluated('c', ['satisfied']) }, null),
    /expectation c#2 is missing from the baseline/,
  )
})

test('a case the baseline could not be evaluated on is unavailable, never zero findings', () => {
  const result = compareCase(evaluated('c', ['satisfied', 'held']), { unavailable: 'binary exited 2' }, null)
  assert.equal(result.unavailable, 'binary exited 2')
  assert.deepEqual(result.expectations.map((o) => o.class), ['unavailable', 'unavailable'])
})

/** Compares prepared pairs of evaluations. */
function compare(pairs, labelChanges = new Map()) {
  return compareCorpus(
    pairs.map(([candidate]) => candidate),
    pairs.map(([, baseline]) => baseline),
    labelChanges,
  )
}

test('totals separate detector changes from label changes and leave pending cases out', () => {
  const lost = [evaluated('lost', ['missing']), { evaluated: evaluated('lost', ['satisfied']) }]
  const gained = [evaluated('gained', ['satisfied']), { evaluated: evaluated('gained', ['missing']) }]
  const relabelled = [evaluated('relabelled', ['missing']), { evaluated: evaluated('relabelled', ['satisfied']) }]
  const pending = [evaluated('held', ['missing'], [], { pending: 'waits on a named defect' }), { evaluated: evaluated('held', ['satisfied']) }]
  const out = compare([lost, gained, relabelled, pending], new Map([['relabelled', 'manifest entry differs']]))
  assert.equal(out.totals.detector.regressed, 1)
  assert.equal(out.totals.detector['newly-satisfied'], 1)
  assert.equal(out.totals.labelChanged.regressed, 1, 'a regression on a relabelled case is not a detector regression')
  assert.equal(out.regressions, 1)
  assert.equal(out.cases.length, 4, 'the pending case is listed')
  assert.deepEqual(out.labelChangedCases, [{ name: 'relabelled', reason: 'manifest entry differs' }])
  assert.deepEqual(out.byRule.map((r) => [r.rule, r.regressed]), [['duplicate-test', 1]])
})

test('new unclaimed findings and new forbidden findings count as regressions', () => {
  const unclaimed = [evaluated('u', ['satisfied'], [unclaimedFinding(5)]), { evaluated: evaluated('u', ['satisfied']) }]
  assert.equal(compare([unclaimed]).regressions, 1)
  const forbidden = [evaluated('f', ['satisfied', 'violated']), { evaluated: evaluated('f', ['satisfied', 'held']) }]
  assert.equal(compare([forbidden]).totals.detector['new-forbidden'], 1)
  assert.equal(compare([forbidden]).regressions, 1)
  const clean = [evaluated('k', ['satisfied', 'held']), { evaluated: evaluated('k', ['satisfied', 'held']) }]
  assert.equal(compare([clean]).regressions, 0)
})

test('unavailable cases are counted and a baseline that ran on none is an error', () => {
  const ok = [evaluated('ok', ['satisfied']), { evaluated: evaluated('ok', ['satisfied']) }]
  const down = [evaluated('down', ['satisfied']), { unavailable: 'crashed' }]
  const out = compare([ok, down])
  assert.equal(out.unavailableCases, 1)
  assert.equal(out.totals.detector.unavailable, 1)
  const fresh = compare([ok, down], new Map([['down', 'new case, absent at v0.5.1']]))
  assert.equal(fresh.unavailableCases, 0, 'a baseline cannot be expected to run a case new since it was built')
  assert.equal(fresh.unavailableOnChangedCases, 1)
  assert.match(renderComparison(fresh).join('\n'), /0 unavailable case\(s\) \(and 1 more on cases new or changed/)
  assert.throws(() => compare([down]), /no comparable run on any case/)
  const crashedPending = [evaluated('held', ['satisfied'], [], { pending: 'waits on a named defect' }), { unavailable: 'crashed' }]
  assert.equal(compare([ok, crashedPending]).unavailableCases, 1, 'a pending case does not excuse a crashed baseline')
  assert.throws(() => compareCorpus([], [], new Map()), /no comparable run/)
  assert.throws(() => compareCorpus([ok[0]], [], new Map()), /0 baseline result\(s\) for 1 candidate/)
})

test('only detector regressions on unchanged, non-pending cases are listed as regressed', () => {
  const lost = [evaluated('lost', ['missing']), { evaluated: evaluated('lost', ['satisfied']) }]
  const moved = [evaluated('moved', ['missing']), { evaluated: evaluated('moved', ['satisfied']) }]
  const held = [evaluated('held', ['missing'], [], { pending: 'waits on a named defect' }), { evaluated: evaluated('held', ['satisfied']) }]
  const fine = [evaluated('fine', ['satisfied']), { evaluated: evaluated('fine', ['satisfied']) }]
  const out = compare([lost, moved, held, fine], new Map([['moved', 'new case']]))
  assert.deepEqual(regressedCases(out).map((c) => c.name), ['lost'])
})

test('the text report names regressions, unavailable and label-changed cases', () => {
  const lost = [evaluated('lost', ['missing'], [unclaimedFinding(9)]), { evaluated: evaluated('lost', ['satisfied']) }]
  const down = [evaluated('down', ['held']), { unavailable: 'binary exited 2' }]
  const moved = [evaluated('moved', ['held']), { evaluated: evaluated('moved', ['held']) }]
  const text = renderComparison(compare([lost, down, moved], new Map([['moved', 'new case, absent at v0.5.1']]))).join('\n')
  assert.match(text, /2 regression\(s\), 1 unavailable case\(s\)/)
  assert.match(text, /lost: lost#1 regressed; new unclaimed duplicate-test @ a\.test\.ts:9/)
  assert.match(text, /unavailable: down -- binary exited 2/)
  assert.match(text, /label-changed: moved -- new case, absent at v0\.5\.1/)
  assert.match(text, /labels or files changed since the baseline \(1 case\(s\)/)
})

/** A fake git answering the few calls the run record makes. */
function fakeGit({ fail = false } = {}) {
  return (args) => {
    if (fail) throw new Error('git failed')
    if (args[0] === 'rev-parse') return 'abc123\n'
    throw new Error(`unexpected git ${args.join(' ')}`)
  }
}

test('repeated unclaimed findings are counted, not collapsed', () => {
  const once = [evaluated('u', ['satisfied'], [unclaimedFinding(5)]), { evaluated: evaluated('u', ['satisfied'], [unclaimedFinding(5)]) }]
  assert.equal(compare([once]).regressions, 0)
  const twice = [evaluated('u', ['satisfied'], [unclaimedFinding(5), unclaimedFinding(5)]), { evaluated: evaluated('u', ['satisfied'], [unclaimedFinding(5)]) }]
  assert.equal(compare([twice]).totals.newUnclaimed, 1)
  assert.equal(compare([twice]).regressions, 1)
  const fewer = [evaluated('u', ['satisfied'], [unclaimedFinding(5)]), { evaluated: evaluated('u', ['satisfied'], [unclaimedFinding(5), unclaimedFinding(5)]) }]
  assert.equal(compare([fewer]).totals.goneUnclaimed, 1)
})


test('the corpus digest follows names and contents', () => {
  const root = mkdtempSync(join(tmpdir(), 'corpus-digest-'))
  mkdirSync(join(root, 'a'))
  writeFileSync(join(root, 'a', 'x.ts'), 'one')
  const first = corpusDigest(root)
  assert.equal(corpusDigest(root), first)
  writeFileSync(join(root, 'a', 'x.ts'), 'two')
  assert.notEqual(corpusDigest(root), first, 'content')
  writeFileSync(join(root, 'a', 'x.ts'), 'one')
  assert.equal(corpusDigest(root), first)
  writeFileSync(join(root, 'a', 'y.ts'), 'one')
  assert.notEqual(corpusDigest(root), first, 'a new file')
})

test('a dangling link in the corpus and a binary named on PATH do not stop the comparison', () => {
  const dir = mkdtempSync(join(tmpdir(), 'run-record-link-'))
  writeFileSync(join(dir, 'x.ts'), '1')
  const before = corpusDigest(dir)
  symlinkSync('missing-target', join(dir, 'dangling'))
  const withLink = corpusDigest(dir)
  assert.notEqual(withLink, before, 'the link is part of the corpus')
  const record = buildRunRecord({ candidate: 'vitest-dedup', baseline: 'vitest-dedup-old', root: dir, ref: null, cases: [], git: fakeGit(), version: () => 'v' })
  assert.equal(record.candidate.sha256, null, 'a name found on PATH has no file to digest here')
  assert.equal(record.corpus.sha256, withLink)
})

test('the run record names both binaries, the corpus, the commits and the case arguments', () => {
  const dir = mkdtempSync(join(tmpdir(), 'run-record-'))
  writeFileSync(join(dir, 'new'), 'candidate')
  writeFileSync(join(dir, 'old'), 'baseline')
  const cases = [{ name: 'a', arguments: ['--rule', 'subsumed-test=warning'] }, { name: 'b', arguments: [] }]
  const record = buildRunRecord({
    candidate: join(dir, 'new'),
    baseline: join(dir, 'old'),
    root: dir,
    ref: 'v0.5.1',
    cases,
    git: fakeGit(),
    version: (binary) => `v for ${binary.split('/').pop()}`,
  })
  assert.notEqual(record.candidate.sha256, record.baseline.sha256)
  assert.equal(record.candidate.version, 'v for new')
  assert.equal(record.baseline.commit, 'abc123')
  assert.equal(record.checkoutCommit, 'abc123')
  assert.match(record.corpus.sha256, /^[0-9a-f]{64}$/)
  assert.deepEqual(record.caseArguments, { a: ['--rule', 'subsumed-test=warning'] })
  const unresolved = buildRunRecord({ candidate: join(dir, 'new'), baseline: join(dir, 'old'), root: dir, ref: null, cases, git: fakeGit({ fail: true }), version: () => 'v' })
  assert.equal(unresolved.baseline.commit, null)
  assert.equal(unresolved.checkoutCommit, null, 'an unavailable commit is recorded as null, not guessed')
})

test('binary versions and git calls report failure rather than guessing', () => {
  assert.match(binaryVersion(process.execPath), /^v\d+/)
  assert.equal(binaryVersion('/nonexistent/analyzer'), 'unavailable')
  assert.match(runGit(['--version'], tmpdir()), /git version/)
  assert.throws(() => runGit(['definitely-not-a-command'], tmpdir()), /failed/)
  assert.throws(() => runGit(['--version'], '/nonexistent/dir'))
})

/** An evaluated case whose run left `unresolved` tests out of comparison. */
const leaving = (name, unresolved) => evaluated(name, ['satisfied'], [], { extraction: { matches: true, unresolved } })

test('a case that leaves more tests out of comparison than the baseline is a regression even when every finding is kept', () => {
  const worse = [leaving('w', 9), { evaluated: leaving('w', 4) }]
  const same = [leaving('s', 3), { evaluated: leaving('s', 3) }]
  const better = [leaving('b', 1), { evaluated: leaving('b', 7) }]
  const out = compare([worse, same, better])
  assert.deepEqual(out.totals.excluded, { baseline: 14, candidate: 13, measuredCases: 3, more: [{ name: 'w', was: 4, is: 9 }], fewer: 1 })
  assert.equal(out.regressions, 1, 'only the rise counts; the fall is an improvement')
  const text = renderComparison(out).join('\n')
  assert.match(text, /tests excluded from comparison: baseline 14, candidate 13 over 3 case\(s\); 1 case\(s\) exclude more, 1 fewer/)
  assert.match(text, /w: excludes more tests from comparison \(4 -> 9\)/)
  assert.equal(compare([better]).regressions, 0)
})

test('exclusion totals leave out what cannot be compared and say so when nothing could be', () => {
  const unstated = [evaluated('u', ['satisfied']), { evaluated: evaluated('u', ['satisfied']) }]
  const oneSide = [leaving('o', 5), { evaluated: evaluated('o', ['satisfied']) }]
  const pending = [evaluated('p', ['satisfied'], [], { pending: 'waits', extraction: { matches: true, unresolved: 9 } }), { evaluated: leaving('p', 1) }]
  const relabelled = [leaving('r', 9), { evaluated: leaving('r', 1) }]
  const out = compare([unstated, oneSide, pending, relabelled], new Map([['r', 'manifest entry differs']]))
  assert.equal(out.totals.excluded.measuredCases, 0)
  assert.equal(out.regressions, 0)
  assert.match(renderComparison(out).join('\n'), /tests excluded from comparison: not measured/)
  assert.equal(excludedLine({ baseline: 0, candidate: 0, measuredCases: 0, more: [], fewer: 0 }).includes('not measured'), true)
  const unavailable = compareCase(leaving('x', 2), { unavailable: 'crashed' }, null)
  assert.deepEqual(unavailable.excluded, { was: null, is: 2, rose: false })
})

test('a rise to exactly the count the case\'s labels pin is the labelled behaviour, not drift', () => {
  const pinned = (name, unresolved, expectedUnresolved) => evaluated(name, ['satisfied'], [], { extraction: { matches: true, unresolved, expectedUnresolved } })
  const labelled = [pinned('l', 2, 2), { evaluated: pinned('l', 0, 2) }]
  const beyond = [pinned('b', 3, 2), { evaluated: pinned('b', 0, 2) }]
  const unlabelled = [pinned('u', 2, null), { evaluated: pinned('u', 0, null) }]
  assert.equal(compare([labelled]).regressions, 0)
  assert.deepEqual(compare([labelled]).totals.excluded.more, [])
  assert.deepEqual(compare([beyond]).totals.excluded.more.map((c) => c.name), ['b'])
  assert.deepEqual(compare([unlabelled]).totals.excluded.more.map((c) => c.name), ['u'])
})

test('comparison data from before the exclusion figures existed still renders and lists nothing for them', () => {
  const old = compare([[evaluated('e', ['satisfied']), { evaluated: evaluated('e', ['satisfied']) }]])
  for (const c of old.cases) delete c.excluded
  delete old.totals.excluded
  assert.deepEqual(regressedCases(old), [])
  assert.match(renderComparison(old).join('\n'), /tests excluded from comparison: not measured/)
  const broken = compare([[evaluated('e', ['missing']), { evaluated: evaluated('e', ['satisfied']) }]])
  delete broken.cases[0].excluded
  assert.match(renderComparison(broken).join('\n'), /e: e#1 regressed/)
})

test('a case that no longer extracts what its labels say is a regression even with no finding at stake', () => {
  const broken = { extraction: { matches: false } }
  const lost = [evaluated('e', ['satisfied'], [], broken), { evaluated: evaluated('e', ['satisfied']) }]
  const out = compare([lost])
  assert.equal(out.totals.extractionRegressed, 1)
  assert.equal(out.regressions, 1)
  assert.match(renderComparison(out).join('\n'), /e: extraction no longer matches the labels/)
  const fixed = [evaluated('e', ['satisfied']), { evaluated: evaluated('e', ['satisfied'], [], broken) }]
  assert.equal(compare([fixed]).regressions, 0)
  const both = [evaluated('e', ['satisfied'], [], broken), { evaluated: evaluated('e', ['satisfied'], [], broken) }]
  assert.equal(compare([both]).regressions, 0, 'broken in both is not news')
  const down = [evaluated('e', ['satisfied']), { unavailable: 'crashed' }]
  assert.equal(compareCase(...down.map((x, i) => (i === 0 ? x : x)), null).extraction, 'unavailable')
})
