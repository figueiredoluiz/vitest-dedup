import assert from 'node:assert/strict'
import test from 'node:test'
import childProcess from 'node:child_process'
import fs from 'node:fs'
import { createRequire, syncBuiltinESMExports } from 'node:module'
import { runRustCoverage, readRustCoverageReport } from './coverage-rust-process.mjs'
import { hookCommands, rustChanged } from '../../dev/verify.mjs'

const manifest = createRequire(import.meta.url)('../../../package.json')

/** Isolate synchronous built-in mocks and restore their named exports even after an assertion fails. */
function withProcess(t, spec, assertions) {
  const calls = [], writes = [], errors = []
  t.mock.method(childProcess, 'spawnSync', (...args) => { calls.push(args); return spec.run })
  t.mock.method(fs, 'writeFileSync', (...args) => { writes.push(args); spec.write?.() })
  t.mock.method(console, 'error', message => errors.push(message))
  syncBuiltinESMExports()
  try { assertions({ calls, writes, errors }) } finally {
    t.mock.restoreAll()
    syncBuiltinESMExports()
  }
}

/** Mock report bytes without filesystem fixtures or cross-test environment changes. */
function withReport(t, read, assertions) {
  t.mock.method(fs, 'readFileSync', read)
  syncBuiltinESMExports()
  try { assertions() } finally {
    t.mock.restoreAll()
    syncBuiltinESMExports()
  }
}

test('Rust I/O: success retains command, bounds, full environment and one combined log write', t => {
  withProcess(t, { run: { status: 0, stdout: 'out\n', stderr: 'err\n' } }, ({ calls, writes, errors }) => {
    assert.equal(runRustCoverage('project-root', 'report.json', 'run.log'), 'out\nerr\n')
    assert.equal(calls.length, 1)
    assert.deepEqual(calls[0], ['cargo', ['llvm-cov', '--all-features', '--workspace', '--locked',
      '--summary-only', '--json', '--output-path', 'report.json'], { cwd: 'project-root',
      env: { ...process.env, CARGO_TERM_QUIET: 'false', CARGO_TERM_VERBOSE: 'false' },
      encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'], maxBuffer: 256 * 1024 * 1024 }])
    assert.notEqual(calls[0][2].env, process.env)
    assert.deepEqual(writes, [['run.log', 'out\nerr\n']])
    assert.deepEqual(errors, [])
  })
})

test('Rust I/O: absent streams retain an empty successful log', t => {
  withProcess(t, { run: { status: 0, stdout: null } }, ({ writes, errors }) => {
    assert.equal(runRustCoverage('root', 'report.json', 'run.log'), '')
    assert.deepEqual(writes, [['run.log', '']])
    assert.deepEqual(errors, [])
  })
})

test('Rust I/O: failure precedence covers startup, nonzero exit and absent status', t => {
  const cases = [
    [{ status: 0, error: new Error('missing cargo') }, 'failed to start: missing cargo'],
    [{ status: 9, signal: 'SIGTERM' }, 'exited 9'],
    [{ status: null, signal: 'SIGTERM' }, 'exited SIGTERM'],
    [{ status: null, signal: null }, 'exited null'],
  ]
  assert.equal(cases.length, 4)
  for (const [run, reason] of cases) withProcess(t, { run }, ({ writes, errors }) => {
    assert.throws(() => runRustCoverage('root', 'report.json', 'run.log'), {
      message: `cargo llvm-cov ${reason}. Last 100 lines above. Install it with \`cargo install cargo-llvm-cov\` if it is missing.`,
    })
    assert.deepEqual(writes, [['run.log', '']])
    assert.deepEqual(errors, [''])
  })
})

test('Rust I/O: a failed child retains the full artifact and prints only its last 100 lines', t => {
  const log = Array.from({ length: 125 }, (_, i) => `line ${i}`).join('\n')
  withProcess(t, { run: { status: 1, stdout: 'prefix\n', stderr: log } }, ({ writes, errors }) => {
    assert.throws(() => runRustCoverage('root', 'report.json', 'run.log'), /exited 1/)
    assert.deepEqual(writes, [['run.log', `prefix\n${log}`]])
    assert.deepEqual(errors, [log.split('\n').slice(-100).join('\n')])
    assert.equal(errors[0].split('\n').length, 100)
  })
})

test('Rust I/O: log write errors propagate before diagnostics for either child outcome', t => {
  const refused = new Error('artifact write refused')
  for (const status of [0, 1]) withProcess(t, {
    run: { status, stdout: 'evidence' }, write: () => { throw refused },
  }, ({ writes, errors }) => {
    assert.throws(() => runRustCoverage('root', 'report.json', 'run.log'), error => error === refused)
    assert.deepEqual(writes, [['run.log', 'evidence']])
    assert.deepEqual(errors, [])
  })
})

test('Rust I/O: valid JSON is passed unchanged to the separate report-schema owner', t => {
  const values = [{ data: [{ totals: {}, files: [] }] }, [], 0, 'value', null]
  assert.equal(values.length, 5)
  for (const value of values) withReport(t, (path, encoding) => {
    assert.equal(path, 'report.json')
    assert.equal(encoding, 'utf8')
    return JSON.stringify(value)
  }, () => assert.deepEqual(readRustCoverageReport('report.json'), value))
})

test('Rust I/O: report read failure remains a failed measurement with its original reason', t => {
  withReport(t, () => { throw new Error('read refused') }, () => {
    assert.throws(() => readRustCoverageReport('report.json'), {
      message: 'cargo llvm-cov produced no parseable report at report.json (read refused). '
        + 'A missing report is a failed measurement, never 0% coverage.',
    })
  })
})

test('Rust I/O: malformed JSON cannot become an empty successful measurement', t => {
  withReport(t, () => '{', () => {
    assert.throws(() => readRustCoverageReport('report.json'), error => {
      assert.match(error.message, /^cargo llvm-cov produced no parseable report at report.json /)
      assert.match(error.message, /A missing report is a failed measurement, never 0% coverage\.$/)
      return true
    })
  })
})

test('gate: process-owner edits select native coverage once without changing sibling inputs', () => {
  const owner = 'scripts/check/lib/coverage-rust-process.mjs'
  for (const paths of [[owner], [owner, 'src/lib.rs'], [owner, 'package.json']]) {
    assert.equal(rustChanged(paths), true)
    const steps = hookCommands('pre-push', paths).map(step => step.join(' '))
    assert.equal(steps.filter(step => step === 'npm run check:coverage:rust').length, 1)
    assert.equal(steps.includes('cargo test --all-targets --all-features --locked'), false)
  }
  assert.equal(rustChanged([`${owner}.bak`, `nested/${owner}`,
    'scripts/check/lib/coverage-rust-process.test.mjs']), false)
})

test('gate: fast verification includes the process-owner assertions exactly once', () => {
  const command = manifest.scripts['test:check-lib'].split(/\s+/)
  assert.deepEqual(command.slice(0, 2), ['node', '--test'])
  assert.equal(command.filter(path => path === 'scripts/check/lib/coverage-rust-process.test.mjs').length, 1)
})
