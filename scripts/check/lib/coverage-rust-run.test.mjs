import assert from 'node:assert/strict'
import test from 'node:test'
import { createRequire } from 'node:module'
import { checkRustTestCount, checkRustTestTargets } from './coverage-rust-run.mjs'
import { hookCommands, rustChanged } from '../../dev/verify.mjs'

const manifest = createRequire(import.meta.url)('../../../package.json')

/** The existing work-performed diagnostic, including its configured threshold. */
function countFailure(ran, minimum) {
  return `rust: the coverage run executed ${ran} test(s), floor is ${minimum}. `
    + 'A coverage percentage over a suite that did not run is not a measurement.'
}

test('Rust run: successful summaries contribute their passed counts exactly once', () => {
  const log = 'test result: ok. 4 passed; 0 failed; 9 ignored\n'
    + 'test result: ok. 0 passed; 0 failed\n'
    + 'test result: ok. 3 passed; 0 failed\n'
  const failures = []
  assert.equal(checkRustTestCount(log, 7, failures), 7)
  assert.deepEqual(failures, [])
})

test('Rust run: the configured count floor keeps its exact boundary', () => {
  const cases = [[0, 0, false], [0, 1, true], [599, 600, true], [600, 600, false], [601, 600, false]]
  assert.equal(cases.length, 5)
  for (const [count, minimum, below] of cases) {
    const failures = []
    assert.equal(checkRustTestCount(`test result: ok. ${count} passed`, minimum, failures), count)
    assert.deepEqual(failures, below ? [countFailure(count, minimum)] : [])
  }
})

test('Rust run: absent successful summaries cannot satisfy a positive floor', () => {
  const logs = ['', 'test result: FAILED. 90 passed', 'test result: ignored. 90 passed', 'test result: ok. 90passed']
  assert.equal(logs.length, 4)
  for (const log of logs) {
    const failures = []
    assert.equal(checkRustTestCount(log, 600, failures), 0)
    assert.deepEqual(failures, [countFailure(0, 600)])
  }
})

test('Rust run: a high aggregate cannot stand in for a missing integration target', () => {
  const failures = []
  const log = 'test result: ok. 1000 passed\nRunning tests/first.rs (binary)\n'
  assert.equal(checkRustTestCount(log, 600, failures), 1000)
  checkRustTestTargets(log, ['tests/first.rs', 'tests/second.rs'], failures)
  assert.deepEqual(failures, ['rust: the coverage run did not run these test targets: tests/second.rs'])
})

test('Rust run: complete target witnesses retain ANSI and platform spelling support', () => {
  const targets = Object.freeze(['tests/first.rs', 'tests/second.rs'])
  const log = '\x1b[1mRunning\x1b[0m tests/first.rs (binary)\r\nRunning tests\\second.rs (binary)\r\n'
  const failures = []
  checkRustTestTargets(log, targets, failures)
  assert.deepEqual(failures, [])
  assert.deepEqual(targets, ['tests/first.rs', 'tests/second.rs'])
})

test('Rust run: both failures append in order without losing earlier diagnostics', () => {
  const failures = ['earlier failure']
  const log = 'test result: ok. 2 passed\n'
  assert.equal(checkRustTestCount(log, 600, failures), 2)
  checkRustTestTargets(log, ['tests/first.rs'], failures)
  assert.deepEqual(failures, ['earlier failure', countFailure(2, 600),
    'rust: the coverage run did not run these test targets: tests/first.rs'])
})

test('Rust run: missing targets retain inventory order and require their exact names', () => {
  const failures = []
  checkRustTestTargets('Running tests/z_extra.rs (binary)\n', ['tests/z.rs', 'tests/a.rs'], failures)
  assert.deepEqual(failures, ['rust: the coverage run did not run these test targets: tests/z.rs, tests/a.rs'])
})

test('Rust run: an empty target inventory preserves the existing accumulator', () => {
  const failures = ['earlier failure']
  checkRustTestTargets('', Object.freeze([]), failures)
  assert.deepEqual(failures, ['earlier failure'])
})

test('gate: native coverage inputs keep exact path matching', () => {
  const helper = 'scripts/check/lib/coverage-rust-run.mjs'
  const inputs = ['scripts/check/check-coverage.mjs', 'scripts/check/lib/coverage-rust-report.mjs',
    helper, 'scripts/check/lib/coverage-floor.mjs', 'scripts/check/lib/coverage-rust-grade.mjs',
    'scripts/check/lib/coverage-format.mjs', 'src/lib.rs', 'Cargo.toml', 'nested/Cargo.lock']
  assert.equal(inputs.length, 9)
  for (const input of inputs) assert.equal(rustChanged([input]), true, input)
  assert.equal(rustChanged(['scripts/check/lib/coverage-rust-run.test.mjs', 'scripts/check/lib/title-cases.mjs',
    `${helper}.bak`, `nested/${helper}`, 'scripts/check/lib/coverage-floor.test.mjs',
    'scripts/check/lib/coverage-floor.mjs.bak', 'nested/scripts/check/lib/coverage-floor.mjs',
    'scripts/check/lib/coverage-rust-grade.test.mjs', 'scripts/check/lib/coverage-format.mjs.bak',
    'nested/scripts/check/lib/coverage-rust-grade.mjs', 'scripts/check/lib/coverage-js-policy.mjs',
    'scripts/check/lib/coverage-platform.mjs.bak', 'nested/scripts/check/lib/coverage-rust-policy.mjs']), false)
})

test('gate: helper changes retain native coverage exactly once in every affected scope', () => {
  const helpers = ['scripts/check/lib/coverage-rust-run.mjs', 'scripts/check/lib/coverage-floor.mjs',
    'scripts/check/lib/coverage-rust-grade.mjs', 'scripts/check/lib/coverage-format.mjs',
    'scripts/check/lib/coverage-platform.mjs', 'scripts/check/lib/coverage-rust-policy.mjs']
  assert.equal(helpers.length, 6)
  for (const helper of helpers) for (const paths of [[helper], [helper, 'src/lib.rs'], [helper, 'package.json']]) {
    const steps = hookCommands('pre-push', paths).map(step => step.join(' '))
    assert.equal(steps.filter(step => step === 'npm run check:coverage:rust').length, 1)
    assert.equal(steps.includes('cargo test --all-targets --all-features --locked'), false)
  }
})

test('gate: fast verification includes the test-run witness assertions', () => {
  const command = manifest.scripts['test:check-lib'].split(/\s+/)
  assert.deepEqual(command.slice(0, 2), ['node', '--test'])
  assert.equal(command.filter(path => path === 'scripts/check/lib/coverage-rust-run.test.mjs').length, 1)
})
