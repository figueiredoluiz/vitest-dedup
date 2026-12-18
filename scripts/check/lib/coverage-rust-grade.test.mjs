import assert from 'node:assert/strict'
import test from 'node:test'
import { createRequire } from 'node:module'
import { reportRustModules } from './coverage-rust-grade.mjs'
import { pad, pct } from './coverage-format.mjs'

const manifest = createRequire(import.meta.url)('../../../package.json')

/** Deliberately disagreeing map/config order and different counts expose ignored inputs. */
function population() {
  return { measured: new Map([
    ['src/a.rs', { lines: { percent: 100, covered: 2, count: 2 } }],
    ['src/z.rs', { lines: { percent: 90, covered: 9, count: 10 } }],
  ]), modules: { 'src/z.rs': 90, 'src/a.rs': 100 } }
}

/** Observe the actual output calls and caller-owned failure accumulator in one invocation. */
function observe(t, input, failures = []) {
  const lines = []
  t.mock.method(console, 'log', line => lines.push(line))
  reportRustModules(failures, input)
  return { lines, failures }
}

/** The established missing-population diagnostic, independent of numeric grading. */
function missing(module) {
  return `rust: module "${module}" carries a coverage floor but does not appear in the report. `
    + 'A module vanishing from a coverage report looks exactly like a module that is fine.'
}

/** The reverse population check retains measured insertion order and its existing wording. */
function unbudgeted(module) {
  return `rust: "${module}" is in the coverage report but has no floor in RUST_MODULES. `
    + 'Add it with its measured value so it cannot regress unnoticed.'
}

test('coverage format: finite and missing values retain exact rendering and padding', () => {
  const values = [[0, '0.00'], [-0, '0.00'], [12.345, '12.35'], [-3.5, '-3.50'],
    [undefined, 'undefined'], [null, 'null'], ['95', '95'], [NaN, 'NaN'],
    [Infinity, 'Infinity'], [-Infinity, '-Infinity'], [true, 'true']]
  const widths = [[12, 5, '   12'], ['abcdef', 3, 'abcdef'], [null, 5, ' null'], [0, 0, '0'], ['雪', 3, '  雪']]
  assert.equal(values.length, 11)
  assert.equal(widths.length, 5)
  for (const [value, expected] of values) assert.equal(pct(value), expected)
  for (const [value, width, expected] of widths) assert.equal(pad(value, width), expected)
})

test('Rust grade: positive rows retain configuration order, formatting and supplied counts', t => {
  const failures = Object.freeze(['earlier failure'])
  const observed = observe(t, population(), failures)
  assert.equal(observed.lines.length, 4)
  assert.deepEqual(observed.lines, [
    '\nrust coverage, per module (llvm-cov line coverage)', '   line%   floor   covered/lines  module',
    '    90.00      90           9/10  src/z.rs', '   100.00     100            2/2  src/a.rs',
  ])
  assert.deepEqual(observed.failures, ['earlier failure'])
})

test('Rust grade: absent and unbudgeted modules retain both population checks', t => {
  const input = population()
  input.measured.delete('src/z.rs')
  input.modules['src/null.rs'] = 80
  input.measured.set('src/null.rs', null).set('src/extra-z.rs', {}).set('src/extra-a.rs', {})
  const observed = observe(t, input, ['earlier failure'])
  assert.equal(observed.lines.length, 3)
  assert.equal(observed.lines[2], '   100.00     100            2/2  src/a.rs')
  assert.deepEqual(observed.failures, ['earlier failure', missing('src/z.rs'), missing('src/null.rs'),
    unbudgeted('src/extra-z.rs'), unbudgeted('src/extra-a.rs')])
})

test('Rust grade: module comparisons reject invalid values and keep the allowance', t => {
  const input = population()
  input.measured.get('src/z.rs').lines.percent = 89.799
  delete input.measured.get('src/a.rs').lines.percent
  input.modules['src/boundary.rs'] = 95
  input.measured.set('src/boundary.rs', { lines: { percent: 94.8, covered: 19, count: 20 } })
  const observed = observe(t, input, ['earlier failure'])
  assert.equal(observed.failures.length, 3)
  assert.deepEqual(observed.failures.map(line => line.split(':', 1)[0]),
    ['earlier failure', 'rust src/z.rs', 'rust src/a.rs'])
  assert.deepEqual(observed.lines.slice(2), [
    '  ! 89.80      90           9/10  src/z.rs', '  !undefined     100            2/2  src/a.rs',
    '    94.80      95          19/20  src/boundary.rs',
  ])
})

test('Rust grade: missing line fields retain their failure and printed uncertainty', t => {
  const input = { measured: new Map([['src/empty.rs', {}]]), modules: { 'src/empty.rs': 90 } }
  const observed = observe(t, input)
  assert.equal(observed.failures.length, 1)
  assert.match(observed.failures[0], /^rust src\/empty\.rs: the measured value is undefined, not a number\./)
  assert.equal(observed.lines.length, 3)
  assert.equal(observed.lines[2], '  !undefined      90 undefined/undefined  src/empty.rs')
})

test('Rust grade: empty configured populations retain both headings', t => {
  const input = { measured: new Map(), modules: {} }
  const observed = observe(t, input, Object.freeze([]))
  assert.deepEqual(observed.lines, ['\nrust coverage, per module (llvm-cov line coverage)',
    '   line%   floor   covered/lines  module'])
  assert.deepEqual(observed.failures, [])
})

/** Later failing rows must remain unvisited when output interrupts the first failing module. */
function interruptedPopulation() {
  const input = population()
  input.measured.get('src/z.rs').lines.percent = 0
  input.measured.get('src/a.rs').lines.percent = 0
  input.measured.set('src/extra.rs', {})
  return input
}

test('Rust grade: output interruption preserves grading and printing interleaving', t => {
  const failures = ['earlier failure'], lines = []
  t.mock.method(console, 'log', line => {
    lines.push(line)
    if (line.endsWith('src/z.rs')) throw new Error('owned output failure')
  })
  assert.throws(() => reportRustModules(failures, interruptedPopulation()), /owned output failure/)
  assert.equal(lines.length, 3)
  assert.deepEqual(failures.map(line => line.split(':', 1)[0]), ['earlier failure', 'rust src/z.rs'])
})

test('gate: fast verification includes Rust grading assertions exactly once', () => {
  const command = manifest.scripts['test:check-lib'].split(/\s+/)
  assert.deepEqual(command.slice(0, 2), ['node', '--test'])
  assert.equal(command.filter(path => path === 'scripts/check/lib/coverage-rust-grade.test.mjs').length, 1)
})
