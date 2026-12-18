import assert from 'node:assert/strict'
import test from 'node:test'
import { createRequire } from 'node:module'
import { checkCoverageFloor } from './coverage-floor.mjs'

const manifest = createRequire(import.meta.url)('../../../package.json')

/** The established rejection text for a value that cannot support a percentage comparison. */
function invalidValue(label, value) {
  return `${label}: the measured value is ${JSON.stringify(value)}, not a number. A floor cannot `
    + 'be checked against a non-number, and a comparison that silently returns false is a '
    + 'passing gate over a failed measurement.'
}

/** The existing finite regression diagnostic, including the fixed allowance. */
function belowFloor(label, measured, floor) {
  return `${label}: ${measured.toFixed(2)}% is below the recorded floor of ${floor}% `
    + '(tolerance 0.2pp). Coverage got worse. Add the tests, or -- if the drop is '
    + 'justified -- lower the floor in this script with the reason in the commit message.'
}

/** Check one boundary case against its independent offset classification and exact diagnostic. */
function finiteCase(floor, offset) {
  const measured = floor + offset
  const failures = ['earlier failure']
  const expected = offset >= -0.2
  assert.equal(checkCoverageFloor(failures, 'owned module', { measured, floor }), expected)
  assert.deepEqual(failures, expected ? ['earlier failure']
    : ['earlier failure', belowFloor('owned module', measured, floor)])
  return expected
}

test('floor: finite percentages retain the tolerance boundary across configured floors', () => {
  const floors = [0, 10, 50, 90, 100]
  const offsets = [-1, -0.201, -0.2, -0.199, 0, 1]
  const outcomes = []
  assert.equal(floors.length * offsets.length, 30)
  for (const floor of floors) for (const offset of offsets) outcomes.push(finiteCase(floor, offset))
  assert.equal(outcomes.filter(Boolean).length, 20)
  assert.equal(outcomes.filter(value => !value).length, 10)
})

test('floor: non-numbers and non-finite values cannot silently satisfy a floor', () => {
  const values = [undefined, null, '95', NaN, Infinity, -Infinity, true, false, [], {}]
  assert.equal(values.length, 10)
  for (const measured of values) {
    const failures = ['earlier failure']
    assert.equal(checkCoverageFloor(failures, 'owned module', { measured, floor: 90 }), false)
    assert.deepEqual(failures, ['earlier failure', invalidValue('owned module', measured)])
  }
})

test('floor: successful checks leave even a frozen failure accumulator untouched', () => {
  const failures = Object.freeze(['earlier failure'])
  assert.equal(checkCoverageFloor(failures, 'js total', { measured: 101, floor: 100 }), true)
  assert.deepEqual(failures, ['earlier failure'])
})

test('floor: module and total labels keep ordered independent diagnostics', () => {
  const labels = ['rust src/lib.rs', 'rust total lines', 'js scripts/owned.mjs', 'js total']
  assert.equal(labels.length, 4)
  const failures = []
  for (const label of labels) {
    assert.equal(checkCoverageFloor(failures, label, { measured: 89, floor: 90 }), false)
  }
  assert.deepEqual(failures, labels.map(label => belowFloor(label, 89, 90)))
})

test('gate: fast verification includes the shared floor comparisons exactly once', () => {
  const command = manifest.scripts['test:check-lib'].split(/\s+/)
  assert.deepEqual(command.slice(0, 2), ['node', '--test'])
  assert.equal(command.filter(path => path === 'scripts/check/lib/coverage-floor.test.mjs').length, 1)
})
