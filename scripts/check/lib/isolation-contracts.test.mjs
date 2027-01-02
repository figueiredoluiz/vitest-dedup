import assert from 'node:assert/strict'
import test from 'node:test'

import { checkExpectation, combineDimensions } from './isolation.mjs'

/** Collect the real index from an owned JSONL producer. */
import { collected } from '../../../npm/test/support/isolation.mjs'

/** Two explicitly located test records for dimensional checks. */
function indexOver([first, second]) {
  const records = [
    { type: 'test', path: 't.test.ts', line: 4, title: 'reads the limit', trivial: false, comparable: true, ...first },
    { type: 'test', path: 't.test.ts', line: 9, title: 'reads the limit', trivial: false, comparable: true, ...second },
  ]
  return {
    byTitle: new Map([['t.test.ts\nreads the limit', records]]),
    byFile: new Map([['t.test.ts', records]]),
    byHookLine: new Map(),
    count: 2,
  }
}

const readSource = () => ''

/** A checked expectation over the two owned fixture locations. */
function expectation(dimensions) {
  return {
    participants: [4, 9].map(line => ({ file: 't.test.ts', line, title: 'reads the limit' })),
    isolates: { dimensions, unchecked: false, unstateable: false, notIsolable: false },
    isolationViolation: null,
  }
}

const RELATIONS = [
  ['object-property', ['contextKey', 'modifierKey'], ['alpha', 'structural']],
  ['for-await', ['contextKey', 'modifierKey'], ['alpha', 'structural', 'behavior']],
  ['literal', ['structural', 'contextKey', 'modifierKey'], ['alpha']],
  ['literal-kind', ['contextKey'], ['alpha', 'structural']],
  ['identifier', ['contextKey', 'modifierKey'], ['alpha', 'structural']],
  ['binding', ['modifierKey'], ['alpha', 'structural']],
  ['type-arguments', ['contextKey', 'modifierKey'], ['alpha', 'structural']],
  ['statement-order', ['contextKey', 'modifierKey'], ['alpha', 'structural', 'behavior']],
  ['context', ['alpha', 'behavior', 'modifierKey'], ['contextKey']],
  ['fixture', ['alpha', 'structural', 'behavior', 'contextKey'], ['modifierKey']],
  ['modifier', ['alpha', 'structural', 'behavior', 'contextKey'], ['modifierKey']],
  ['callback-form', ['behavior', 'contextKey', 'modifierKey'], ['alpha', 'structural']],
]

for (const [dimension, equal, differ] of RELATIONS) {
  test(`${dimension} requires its agreement and distinction evidence`, () => {
    const left = { alpha: 'a', structural: 's', behavior: 'b', contextKey: 'c', modifierKey: 'm' }
    const right = { ...left, ...Object.fromEntries(differ.map(field => [field, `${left[field]}2`])) }
    const check = value => checkExpectation(expectation([dimension]), indexOver([left, value]), readSource)
    assert.equal(check(right).status, 'ok')
    for (const field of equal) {
      const result = check({ ...right, [field]: 'undeclared difference' })
      assert.equal(result.status, 'fail', field)
      assert.match(result.message, new RegExp(field))
    }
    for (const field of differ) {
      const result = check({ ...right, [field]: left[field] })
      assert.equal(result.status, 'fail', field)
      assert.match(result.message, new RegExp(field))
    }
  })
}

test('combining dimensions intersects agreements and gives distinctions precedence', () => {
  assert.deepEqual(combineDimensions([]), { equal: [], differ: [], differWhenRead: [] })
  const combined = combineDimensions(['literal', 'identifier'])
  assert.deepEqual(new Set(combined.equal), new Set(['contextKey', 'modifierKey']))
  assert.deepEqual(new Set(combined.differ), new Set(['alpha', 'structural']))
  assert.deepEqual(combined.differWhenRead, [])
  const result = checkExpectation(expectation(['literal', 'suite-path']), indexOver([{}, {}]), readSource)
  assert.equal(result.status, 'fail')
  assert.match(result.message, /mixes dimensions/)
})

test('collector retains every test, ignores unrelated records and keys nested paths by basename', () => {
  const records = [4, 9].map(line => ({ type: 'test', path: 'nested/t.test.ts', line, title: 'same' }))
  const index = collected([{ type: 'summary' }, ...records])
  assert.equal(index.count, 2)
  assert.deepEqual(index.byTitle.get('t.test.ts\nsame'), records)
  assert.deepEqual(index.byFile.get('t.test.ts'), records)
  assert.equal(index.byHookLine.size, 0)
})

test('missing, stale and excessive participants cannot become checked expectations', () => {
  const index = indexOver([{}, {}])
  const wanted = expectation(['literal'])
  assert.match(checkExpectation(wanted, index, () => null).message, /cannot read/)
  wanted.participants[0].line = 5
  assert.match(checkExpectation(wanted, index, readSource).message, /analyzer reports.*line 4/)
  wanted.participants[0].line = 4
  wanted.participants.push({ ...wanted.participants[1] })
  assert.match(checkExpectation(wanted, index, readSource).message, /only 2 test/)
})

test('unrecorded declarations validate their source even when explicitly opted out', () => {
  const empty = { byTitle: new Map(), byFile: new Map(), byHookLine: new Map(), count: 0 }
  const wanted = expectation(['literal'])
  assert.match(checkExpectation(wanted, empty, () => '').message, /past the end/)
  assert.match(checkExpectation(wanted, empty, () => '\n'.repeat(9)).message, /does not mention/)
  const source = Array(9).fill('reads the limit').join('\n')
  assert.match(checkExpectation(wanted, empty, () => source).message, /no .*fingerprints record/)
  wanted.isolates = { unchecked: true, reason: 'record unavailable' }
  assert.deepEqual(checkExpectation(wanted, empty, () => source), { status: 'unchecked', message: 'record unavailable' })
  wanted.isolates = { notIsolable: true, reason: 'ineligible declarations' }
  assert.equal(checkExpectation(wanted, empty, () => source).status, 'not-isolable')
})

test('comparison and view prerequisites fail independently of the declared relation', () => {
  const wanted = expectation(['literal'])
  const first = { alpha: 'a', structural: 's', behavior: 'b', contextKey: 'c', modifierKey: 'm' }
  const second = { ...first, alpha: 'other' }
  for (const [override, message] of [
    [{ comparable: undefined }, /no `comparable` field/],
    [{ comparable: false }, /comparable: false/],
    [{ trivial: true }, /trivial body/],
    [{ structural: null }, /evidence is unavailable/],
  ]) {
    const result = checkExpectation(wanted, indexOver([first, { ...second, ...override }]), readSource)
    assert.equal(result.status, 'fail')
    assert.match(result.message, message)
  }
  wanted.isolationViolation = 'known mismatch'
  assert.equal(checkExpectation(wanted, indexOver([first, first]), readSource).status, 'violation')
  const stale = checkExpectation(wanted, indexOver([first, second]), readSource)
  assert.equal(stale.status, 'fail')
  assert.match(stale.message, /now PASSES/)
})

test('hook relations require one hook of the named kind and a nontrivial body', () => {
  const hooks = [4, 9].map((line, i) => ({ type: 'hook', path: 't.test.ts', line,
    kind: 'beforeEach', alpha: `a${i}`, structural: 's', trivial: false }))
  const wanted = expectation(['hook-literal'])
  wanted.participants.forEach(participant => { participant.title = 'beforeEach' })
  const check = records => checkExpectation(wanted, collected(records), readSource)
  assert.equal(check(hooks).status, 'ok')
  assert.match(check([...hooks, hooks[0]]).message, /Put each hook on its own line/)
  assert.match(check([{ ...hooks[0], kind: 'afterEach' }, hooks[1]]).message, /analyzer recorded afterEach/)
  assert.match(check([{ ...hooks[0], trivial: true }, hooks[1]]).message, /trivial body/)
  assert.match(check([hooks[0], { ...hooks[1], alpha: hooks[0].alpha }]).message, /must still tell/)
  assert.match(check([hooks[0], { ...hooks[1], structural: 'other' }]).message, /must agree/)
})

test('suite-path validates both the shared leaf and distinct full titles', () => {
  const wanted = expectation(['suite-path'])
  const check = titles => {
    const index = indexOver([{}, {}])
    const rows = index.byFile.get('t.test.ts')
    rows.forEach((row, i) => { row.title = titles[i] })
    wanted.participants.forEach((participant, i) => { participant.title = titles[i] })
    index.byTitle = new Map()
    for (const row of rows) {
      const key = `t.test.ts\n${row.title}`
      index.byTitle.set(key, [...(index.byTitle.get(key) ?? []), row])
    }
    return checkExpectation(wanted, index, readSource)
  }
  assert.equal(check(['first > leaf', 'second > leaf']).status, 'ok')
  assert.match(check(['first > leaf', 'second > other']).message, /share a LEAF title/)
  assert.match(check(['same > leaf', 'same > leaf']).message, /DIFFERENT full titles/)
})

/** Same-named suites must resolve children by declaration position, not title alone. */
function suiteResult(overrides = {}) {
  const records = [5, 10].map((line, i) => ({ type: 'test', path: 't.test.ts', line,
    title: 'suite > child', comparable: true, trivial: false, structural: `s${i}`,
    contextKey: 'c', modifierKey: 'm', ...(i === 1 ? overrides : {}) }))
  const wanted = expectation(['suite-children'])
  wanted.participants.forEach(participant => { participant.title = 'suite' })
  const source = Array(10).fill('suite').join('\n')
  return checkExpectation(wanted, collected(records), () => source)
}

test('same-named suites own distinct children and require one structural difference only', () => {
  assert.equal(suiteResult().status, 'ok')
  for (const [override, message] of [
    [{ structural: 's0' }, /none does/],
    [{ title: 'suite > another child' }, /same child titles/],
    [{ comparable: undefined }, /no `comparable` field/],
    [{ comparable: false }, /comparable: false/],
    [{ trivial: true }, /trivial body/],
    [{ structural: null }, /evidence is unavailable/],
    [{ contextKey: 'different' }, /agree on `contextKey`/],
    [{ modifierKey: 'different' }, /agree on `modifierKey`/],
    [{ line: 8 }, /suite with no children/],
  ]) {
    const result = suiteResult(override)
    assert.equal(result.status, 'fail')
    assert.match(result.message, message)
  }
  const result = checkExpectation(expectation(['suite-children']), indexOver([{}, {}]), readSource)
  assert.equal(result.status, 'fail')
  assert.match(result.message, /test rather than.*suite/)
})
