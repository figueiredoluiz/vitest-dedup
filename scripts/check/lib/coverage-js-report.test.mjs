import assert from 'node:assert/strict'
import test from 'node:test'
import { reportJsModules, reportJsTotals } from './coverage-js-report.mjs'

test('JS coverage rows use configured order and keep failing rows in the weighted total', t => {
  const logs = t.mock.method(console, 'log', () => {})
  const failures = []
  const lcov = new Map([
    ['below.mjs', { found: 40, hit: 20, percent: 50 }],
    ['extra.mjs', { found: 100, hit: 100, percent: 100 }],
    ['pass.mjs', { found: 10, hit: 9, percent: 90 }],
  ])
  const measured = { 'pass.mjs': 90, 'absent.mjs': 85, 'below.mjs': 80 }
  const totals = reportJsModules(failures, { lcov, measured })
  assert.deepEqual(totals, { found: 50, hit: 29 })
  assert.deepEqual(logs.mock.calls.map(call => call.arguments), [
    ['\njs coverage, per module (node --experimental-test-coverage, line coverage)'],
    ['   line%   floor   covered/lines  module'],
    ['    90.00      90           9/10  pass.mjs'],
    ['  ! 50.00      80          20/40  below.mjs'],
  ])
  assert.equal(failures.length, 2)
  assert.match(failures[0], /^js: module "absent\.mjs" carries a coverage floor but does not appear in the lcov report\./)
  assert.match(failures[1], /^js below\.mjs: 50\.00% is below the recorded floor of 80%/)
})

test('JS coverage totals preserve aggregate failures, configured counts and deferrals', t => {
  const logs = t.mock.method(console, 'log', () => {})
  const failures = ['prior module failure']
  reportJsTotals(failures, {
    totals: { found: 50, hit: 29 }, floor: 75, target: 95, count: 3, unmeasured: 2, ran: 128, files: 14,
    deferred: { 'native.mjs': 82 },
  })
  assert.deepEqual(logs.mock.calls.map(call => call.arguments), [
    ['\njs totals'],
    ['  58.00% line over the 3 measured module(s) (floor 75%, target 95%)'],
    ['  2 production file(s) not measured at all, each with a recorded reason in JS_NOT_MEASURED'],
    ['  128 tests executed across 14 file(s)'],
    ['  native.mjs: native coverage deferred to macOS CI (floor 82%)'],
  ])
  assert.equal(failures.length, 2)
  assert.equal(failures[0], 'prior module failure')
  assert.match(failures[1], /^js total: 58\.00% is below the recorded floor of 75%/)
})

test('JS coverage renders an invalid measurement and retains its floor failure', t => {
  const logs = t.mock.method(console, 'log', () => {})
  const failures = []
  const lcov = new Map([['invalid.mjs', { found: 4, hit: NaN, percent: NaN }]])
  const totals = reportJsModules(failures, { lcov, measured: { 'invalid.mjs': 70 } })
  assert.deepEqual(totals, { found: 4, hit: NaN })
  assert.deepEqual(logs.mock.calls.at(-1).arguments, ['  !   NaN      70          NaN/4  invalid.mjs'])
  assert.equal(failures.length, 1)
  assert.match(failures[0], /^js invalid\.mjs: the measured value is null, not a number\./)
})

test('JS coverage totals render zero lines and the exact floor without deferral', t => {
  const logs = t.mock.method(console, 'log', () => {})
  const failures = []
  reportJsTotals(failures, {
    totals: { found: 0, hit: 0 }, floor: 0, target: 95, count: 0, unmeasured: 0,
    ran: 100, files: 7, deferred: {},
  })
  assert.deepEqual(failures, [])
  assert.deepEqual(logs.mock.calls.map(call => call.arguments), [
    ['\njs totals'],
    ['  0.00% line over the 0 measured module(s) (floor 0%, target 95%)'],
    ['  0 production file(s) not measured at all, each with a recorded reason in JS_NOT_MEASURED'],
    ['  100 tests executed across 7 file(s)'],
  ])
})
