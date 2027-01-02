import assert from 'node:assert/strict'
import test from 'node:test'
import { compareDirectory } from './collection-oracle.mjs'

/** A trusted collection; each override isolates the reason that invalidates it. */
const collected = (over = {}) => ({
  tests: [], tasks: [], hooks: [], suiteHookCount: 0, registrationCount: 0,
  unlocatedRegistrations: 0, stubReads: [], collectErrors: [], unprobed: false, ...over,
})

/** Both a helper and an ordinary test retain hooks independently of skipped collection. */
const analyzer = () => ({
  tests: new Map(), excluded: new Set(['a.test.ts']),
  hooks: new Map([['helper.ts', ['beforeEach@helper.ts:1']], ['good.test.ts', ['afterEach@good.test.ts:2']]]),
})

test('skip reasons have a deciding higher-priority condition rather than an arbitrary bucket', () => {
  const cases = [
    ['../a.test.ts', { overlapping: true }, 'outside-root'],
    ['a.test.ts', { overlapping: true, collectErrors: ['broken'], stubReads: ['x'] }, 'overlapping-projects'],
    ['a.test-d.ts', { unprobed: true, collectErrors: ['broken'] }, 'type-test'],
    ['a.test.ts', { collectErrors: ['broken'], stubReads: ['x'], unprobed: true }, 'uncollectable'],
    ['a.test.ts', { stubReads: ['x'], unprobed: true }, 'stubbed'],
    ['a.test.ts', { unprobed: true }, 'excluded'],
    ['other.test.ts', { unprobed: true }, 'probe-error'],
    ['other.test.ts', {}, 'other-major'],
  ]
  for (const [path, over, reason] of cases) {
    const result = compareDirectory(new Map([[path, collected(over)]]), analyzer(), new Map(), { otherMajor: true })
    assert.deepEqual(result.compared, [], path)
    assert.deepEqual(result.skipped.get(reason).map(entry => entry.path), [path], reason)
    assert.equal([...result.skipped.values()].flat().filter(entry => entry.path === path).length, 1, reason)
  }
})

test('every untrusted collection class withholds unknown helper hooks while retaining ordinary evidence', () => {
  for (const over of [{ collectErrors: ['broken'] }, { stubReads: ['missing'] }, { overlapping: true }, { unprobed: true }]) {
    const files = new Map([['bad.test.ts', collected(over)], ['good.test.ts', collected()]])
    const result = compareDirectory(files, analyzer())
    assert.deepEqual(result.compared, ['good.test.ts'])
    assert.deepEqual(result.skipped.get('undetermined-hook'), [{ path: 'helper.ts', detail: 'beforeEach@helper.ts:1' }])
    assert.deepEqual(result.disagreements, [{ path: 'good.test.ts', kind: 'extra-hook', item: 'afterEach@good.test.ts:2' }])
  }
  const trusted = compareDirectory(new Map([['good.test.ts', collected()]]), analyzer())
  assert.deepEqual(trusted.disagreements.map(entry => entry.item).sort(), ['afterEach@good.test.ts:2', 'beforeEach@helper.ts:1'])
})

test('benchmark and type-test helper hooks are exempt while an ordinary helper remains observable', () => {
  const model = analyzer()
  for (const path of ['perf.bench.ts', 'types.test-d.ts']) model.hooks.set(path, [`beforeEach@${path}:1`])
  const result = compareDirectory(new Map(), model)
  assert.deepEqual(result.disagreements.map(entry => entry.item).sort(), ['afterEach@good.test.ts:2', 'beforeEach@helper.ts:1'])
  assert.equal(result.hooksCompared, 0)
})
