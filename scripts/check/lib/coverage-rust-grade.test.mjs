import assert from 'node:assert/strict'
import test from 'node:test'
import { createRequire } from 'node:module'
import { reportRustModules, reportRustTotals } from './coverage-rust-grade.mjs'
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

/** Distinct percentages and configured order prevent a selector from borrowing another total. */
function totalPopulation() {
  return { totals: { lines: { percent: 95 }, regions: { percent: 85 },
    functions: { percent: 90 }, extra: { percent: 0 } },
  policy: [
    { kind: 'regions', floor: 85, read: totals => totals.regions?.percent },
    { kind: 'functions', floor: 90, read: totals => totals.functions?.percent },
    { kind: 'lines', floor: 95, read: totals => totals.lines?.percent },
  ], target: 77, ran: 733 }
}

/** Capture aggregate output without replacing the caller's failure accumulator. */
function observeTotals(t, input, failures = []) {
  const lines = []
  t.mock.method(console, 'log', line => lines.push(line))
  reportRustTotals(failures, input)
  return { lines, failures }
}

test('Rust totals: policy order, floors, target and count retain exact output', t => {
  const observed = observeTotals(t, totalPopulation(), Object.freeze(['earlier failure']))
  assert.equal(observed.lines.length, 5)
  assert.deepEqual(observed.lines, ['\nrust totals',
    '   85.00% regions (floor 85%, target 77%)',
    '   90.00% functions (floor 90%, target 77%)',
    '   95.00% lines (floor 95%, target 77%)', '  733 tests executed'])
  assert.deepEqual(observed.failures, ['earlier failure'])
})

test('Rust totals: below-floor, missing and allowance-boundary measurements stay distinct', t => {
  const input = totalPopulation()
  input.totals.regions.percent = undefined
  input.totals.functions.percent = 89.8
  input.totals.lines.percent = 94.799
  const observed = observeTotals(t, input, ['earlier failure'])
  assert.equal(observed.failures.length, 3)
  assert.deepEqual(observed.failures.map(line => line.split(':', 1)[0]),
    ['earlier failure', 'rust total regions', 'rust total lines'])
  assert.deepEqual(observed.lines, ['\nrust totals',
    '  undefined% regions (floor 85%, target 77%)',
    '   89.80% functions (floor 90%, target 77%)',
    '   94.80% lines (floor 95%, target 77%)', '  733 tests executed'])
})

test('Rust totals: malformed percentages fail without dropping the other totals', t => {
  const values = [undefined, null, NaN, Infinity, -Infinity, '95', true, {}, []]
  assert.equal(values.length, 9)
  for (const value of values) {
    const input = totalPopulation()
    input.totals.lines.percent = value
    const observed = observeTotals(t, input)
    assert.equal(observed.failures.length, 1)
    assert.match(observed.failures[0], /^rust total lines:/)
    assert.equal(observed.lines.length, 5)
    assert.deepEqual(observed.lines.slice(0, 3), ['\nrust totals',
      '   85.00% regions (floor 85%, target 77%)', '   90.00% functions (floor 90%, target 77%)'])
  }
})

test('Rust totals: absent and null summaries retain visible uncertainty', t => {
  const input = totalPopulation()
  input.totals = { regions: null, functions: {}, lines: { percent: null } }
  const observed = observeTotals(t, input)
  assert.equal(observed.failures.length, 3)
  assert.deepEqual(observed.failures.map(line => line.split(':', 1)[0]),
    ['rust total regions', 'rust total functions', 'rust total lines'])
  assert.deepEqual(observed.lines, ['\nrust totals',
    '  undefined% regions (floor 85%, target 77%)',
    '  undefined% functions (floor 90%, target 77%)',
    '    null% lines (floor 95%, target 77%)', '  733 tests executed'])
})

test('Rust totals: empty policy retains heading and supplied zero test count', t => {
  const observed = observeTotals(t, { totals: {}, policy: [], target: 3, ran: 0 }, Object.freeze([]))
  assert.deepEqual(observed.lines, ['\nrust totals', '  0 tests executed'])
  assert.deepEqual(observed.failures, [])
})

test('Rust totals: a different configured dimension uses its own measurement and floor', t => {
  const input = { totals: { statements: { percent: 71 } },
    policy: [{ kind: 'statements', floor: 70, read: totals => totals.statements?.percent }],
    target: 2, ran: 4 }
  const observed = observeTotals(t, input, Object.freeze([]))
  assert.deepEqual(observed.lines, ['\nrust totals',
    '   71.00% statements (floor 70%, target 2%)', '  4 tests executed'])
  assert.deepEqual(observed.failures, [])
})

test('Rust totals: interrupted output stops later grading and the count line', t => {
  const input = totalPopulation(), failures = ['earlier failure'], lines = []
  input.totals.regions.percent = 0
  input.totals.functions.percent = 0
  input.totals.lines.percent = 0
  t.mock.method(console, 'log', line => {
    lines.push(line)
    if (line.includes('% regions ')) throw new Error('owned total output failure')
  })
  assert.throws(() => reportRustTotals(failures, input), /owned total output failure/)
  assert.equal(lines.length, 2)
  assert.deepEqual(failures.map(line => line.split(':', 1)[0]), ['earlier failure', 'rust total regions'])
})
