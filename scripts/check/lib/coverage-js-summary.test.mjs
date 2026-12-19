import assert from 'node:assert/strict'
import nodeTest, { mock } from 'node:test'
import childProcess from 'node:child_process'
import fs from 'node:fs'
import { createRequire, syncBuiltinESMExports } from 'node:module'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { stripVTControlCharacters } from 'node:util'
import { isMainThread, parentPort, Worker, workerData } from 'node:worker_threads'
import { parse } from '@babel/parser'
import { parseLcov } from './coverage-js-lcov.mjs'
import { jsTestSummary } from './coverage-js-summary.mjs'

const test = isMainThread ? nodeTest : () => {}
const controller = join(import.meta.dirname, '../check-coverage.mjs')
const diagnostic = 'could not read a pass/fail summary from the JS coverage run'

test('JS summary: the fast suite registers these cases exactly once', () => {
  const manifest = createRequire(import.meta.url)('../../../package.json')
  const command = manifest.scripts['test:check-lib'].split(/\s+/)
  assert.deepEqual(command.slice(0, 2), ['node', '--test'])
  assert.equal(command.filter(path => path === 'scripts/check/lib/coverage-js-summary.test.mjs').length, 1)
  assert.equal(command.filter(path => path === 'scripts/check/lib/coverage-js-lcov.test.mjs').length, 1)
})

test('JS summary: distinct fields retain values across prefixes and line endings', () => {
  const cases = ['ℹ', '_', ' '].flatMap(prefix => ['\n', '\r\n', '\r'].flatMap(ending => {
    return [[0, 0, 0], [120, 3, 17], [97, 0, 3], [8, 13, 21]].map(([pass, fail, skipped]) => ({
      log: [`${prefix} pass ${pass}`, `${prefix} fail ${fail}`, `${prefix} skip ${skipped}`].join(ending),
      expected: { pass, fail, skipped },
    }))
  }))
  assert.equal(cases.length, 36)
  for (const { log, expected } of cases) assert.deepEqual(jsTestSummary(log), expected)
})

test('JS summary: first whole-line matches win and leading zeros retain numeric conversion', () => {
  const log = 'ℹ pass 0012\nℹ fail 03\nℹ skip 004\nℹ pass 99\nℹ fail 99\nℹ skipped 99'
  assert.deepEqual(jsTestSummary(log), { pass: 12, fail: 3, skipped: 4 })
})

test('JS summary: absent, malformed and overflowing mandatory fields retain the exact refusal', () => {
  const invalid = ['', 'ℹ pass 2', 'ℹ fail 0', 'ℹ pass -1\nℹ fail 0', 'ℹ pass 1.5\nℹ fail 0',
    'ℹ pass text\nℹ fail 0', 'ℹ pass 2\nℹ fail -1', 'ℹ pass 2\nℹ fail 0 suffix',
    'ℹ pass ' + '9'.repeat(400) + '\nℹ fail 0', 'ℹ pass 2\nℹ fail ' + '9'.repeat(400),
    'prefix pass 2\nℹ fail 0', 'ℹ passed 2\nℹ fail 0']
  assert.equal(invalid.length, 12)
  for (const log of invalid) assert.throws(() => jsTestSummary(log), { message: diagnostic })
})

test('JS summary: an optional field preserves uncertainty without refusing the mandatory counts', () => {
  const cases = ['', '\nℹ skip text', '\nℹ skip -1', '\nℹ skipped 4 suffix']
  assert.equal(cases.length, 4)
  for (const suffix of cases) {
    assert.deepEqual(jsTestSummary('ℹ pass 2\nℹ fail 1' + suffix), { pass: 2, fail: 1, skipped: NaN })
  }
  assert.deepEqual(jsTestSummary('ℹ pass 2\nℹ fail 1\nℹ skip ' + '9'.repeat(400)),
    { pass: 2, fail: 1, skipped: Infinity })
})

/** Build a Node suite and its measured production module in one disposable directory. */
function createNodeCoverageFixture(t) {
  const directory = fs.mkdtempSync(join(tmpdir(), 'coverage-js-summary-'))
  t.after(() => fs.rmSync(directory, { recursive: true, force: true }))
  const fixtures = {
    'measured.mjs': 'export const sample = 2\n',
    'summary.test.mjs': `import assert from 'node:assert/strict'
import test from 'node:test'
import { sample } from './measured.mjs'
test('first', () => assert.equal(sample, 2))
test('second', () => {})
test.skip('skipped', () => {})
`,
  }
  for (const [name, source] of Object.entries(fixtures)) fs.writeFileSync(join(directory, name), source)
  return directory
}

test('JS coverage: counts skipped tests and reads line totals from real Node reports', t => {
  const cwd = createNodeCoverageFixture(t)
  const env = { ...process.env }
  delete env.NODE_TEST_CONTEXT
  const options = { cwd, encoding: 'utf8', env, timeout: 10000 }
  const spec = childProcess.execFileSync(process.execPath, ['--test', '--test-reporter=spec', 'summary.test.mjs'], options)
  const lcov = childProcess.execFileSync(process.execPath, [
    '--test', '--experimental-test-coverage', '--test-coverage-exclude=**/*.test.mjs',
    '--test-reporter=lcov', 'summary.test.mjs',
  ], options)
  assert.deepEqual(jsTestSummary(stripVTControlCharacters(spec)), { pass: 2, fail: 0, skipped: 1 })
  assert.deepEqual([...parseLcov(lcov, String)], [['measured.mjs', { found: 1, hit: 1, percent: 100 }]])
})

/** Build a complete positive coverage report from the controller's existing module policy. */
function positiveCoverage() {
  const body = parse(fs.readFileSync(controller, 'utf8'), { sourceType: 'module' }).program.body
  const tables = body.flatMap(node => node.type === 'VariableDeclaration' ? node.declarations : [])
    .filter(node => node.id.type === 'Identifier' && node.id.name === 'JS_MODULES')
  assert.equal(tables.length, 1)
  assert.equal(tables[0].init.type, 'ObjectExpression')
  const names = tables[0].init.properties.map(property => {
    assert.equal(property.type, 'ObjectProperty')
    assert.equal(property.key.type, 'StringLiteral')
    return property.key.value
  })
  assert.ok(names.length > 0)
  return names.map(name => `SF:${name}\nLF:100\nLH:100\nend_of_record\n`).join('')
}

/** Read only the two owned reports after loading dependencies; refuse every unexpected read. */
function installReportReads(reports, work, events) {
  mock.method(fs, 'readFileSync', file => {
    if (file === join(work, 'js-test.log')) {
      events.reads.push('summary')
      assert.equal(events.childLogs.length, 1, 'the child log must precede the report read')
      if (reports.log === undefined) throw new Error('missing spec report')
      return reports.log
    }
    if (file === join(work, 'js-cov.lcov')) { events.reads.push('lcov'); return reports.lcov }
    throw new Error('unexpected report read')
  })
  syncBuiltinESMExports()
}

/** Observe only the filesystem and console effects belonging to this isolated worker. */
function mockSummaryEffects(work, events, writeError) {
  mock.method(fs, 'mkdtempSync', () => work)
  mock.method(fs, 'globSync', () => [])
  mock.method(fs, 'writeFileSync', (path, content) => {
    assert.equal(path, join(work, 'js-child.log'))
    events.childLogs.push(content)
    if (writeError) throw new Error(writeError)
  })
  mock.method(fs, 'rmSync', path => { events.removals.push(path) })
  mock.method(console, 'log', (...args) => { events.logs.push(args.join(' ')) })
  mock.method(console, 'error', (...args) => { events.errors.push(args.join(' ')) })
}

/** Replace the producer without changing the real entry point's exit. */
function installSummaryContext(spec, work, lcov) {
  const events = { children: 0, childLogs: [], reads: [], logs: [], errors: [], removals: [] }
  mockSummaryEffects(work, events, spec.writeError)
  mock.method(childProcess, 'spawnSync', (executable, argv, options) => {
    events.children++
    assert.equal(executable, process.execPath)
    assert.deepEqual(argv.slice(0, 8), [
      '--test',
      '--experimental-test-coverage',
      '--test-coverage-exclude=**/*.test.mjs',
      '--test-coverage-exclude=**/collection-probe-runner.mjs',
      '--test-reporter=spec',
      `--test-reporter-destination=${join(work, 'js-test.log')}`,
      '--test-reporter=lcov',
      `--test-reporter-destination=${join(work, 'js-cov.lcov')}`,
    ])
    assert.ok(argv.includes('scripts/dev/verify.test.mjs'))
    assert.deepEqual(options, {
      cwd: join(import.meta.dirname, '../../..'),
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'pipe'],
      maxBuffer: 64 * 1024 * 1024,
    })
    installReportReads({ log: spec.log, lcov }, work, events)
    return { status: 0, stdout: 'owned child output', stderr: '', ...spec.run }
  })
  process.argv = [process.execPath, controller, '--js']
  delete process.env.VITEST_DEDUP_KEEP_COVERAGE_LOG
  process.once('exit', code => parentPort.postMessage({ code, events }))
  syncBuiltinESMExports()
}

/** Import dependencies before observing reports, using one canonical controller per worker. */
async function observeSummary(spec, work) {
  for (const name of ['coverage-platform', 'coverage-rust-report', 'coverage-rust-run',
    'coverage-rust-process', 'coverage-floor', 'coverage-format', 'coverage-rust-grade']) {
    await import(new URL(`./${name}.mjs`, import.meta.url))
  }
  const lcov = spec.lcov ?? positiveCoverage()
  installSummaryContext(spec, work, lcov)
  try { await import(new URL('../check-coverage.mjs', import.meta.url)) }
  catch (cause) { throw new Error('coverage controller import failed', { cause }) }
  parentPort.postMessage('summary-checked')
}

/** Verify the captured process output and the report reads that followed it. */
function assertChildCapture(events, spec) {
  assert.equal(events.children, 1)
  assert.deepEqual(events.reads, spec.reads ?? ['summary', 'lcov'])
  assert.deepEqual(events.childLogs, [spec.childLog ?? 'exit 0\nowned child output'])
  if (spec.output) {
    assert.deepEqual(events.removals, [])
    assert.ok(events.errors.includes(spec.output))
  }
}

/** Check the reported count, terminal result and cleanup after grading. */
function assertSummaryResult(observed, completed, spec) {
  const expected = spec.error ? 1 : 0
  const failures = observed.events.errors.filter(line => line.trimStart().startsWith('FAIL:'))
  assert.equal(failures.length, expected)
  if (spec.error) assert.ok(observed.events.errors.some(line => line.includes(spec.error)))
  else {
    assert.ok(completed, 'missing assertion completion')
    assert.equal(observed.events.removals.length, 1)
    assert.ok(observed.events.logs.some(line => line.includes(`${spec.ran} tests executed across`)))
  }
}

/** Preserve a worker exception and require the observed terminal code before inspecting results. */
function assertSummaryExit({ code, observed, completed, failure }, spec) {
  if (failure) throw failure
  assert.equal(code, spec.error ? 1 : 0)
  assert.ok(observed, 'missing native exit observations')
  assert.equal(observed.code, code)
  assertChildCapture(observed.events, spec)
  assertSummaryResult(observed, completed, spec)
}

/** Bound and isolate a real controller invocation while retaining a short failure diagnostic. */
function runSummaryWorker(t, spec) {
  return new Promise((resolveWorker, rejectWorker) => {
    const worker = new Worker(import.meta.filename, { workerData: spec, stdout: true, stderr: true })
    let observed, failure, completed = false, output = ''
    const capture = chunk => { output = (output + chunk).slice(-4000) }
    worker.stdout.on('data', capture)
    worker.stderr.on('data', capture)
    worker.once('error', error => { failure = error })
    worker.on('message', message => {
      if (message === 'summary-checked') completed = true
      else {
        if (observed) failure = new Error('duplicate native exit observations')
        observed = message
      }
    })
    worker.once('exit', code => {
      try {
        assertSummaryExit({ code, observed, completed, failure }, spec)
        resolveWorker()
      } catch (cause) { rejectWorker(new Error(`summary worker exited ${code}\n${output}`, { cause })) }
    })
    t.after(() => worker.terminate())
  })
}

const controllerCases = [
  { name: 'distinct positive counts in a colored report', log: '\x1b[36mℹ\x1b[0m pass 120\nℹ fail 0\nℹ skip 7', ran: 127 },
  { name: 'optional count reaches the work floor', log: 'ℹ pass 97\nℹ fail 0\nℹ skipped 3', ran: 100 },
  { name: 'reported failures', log: 'ℹ pass 120\nℹ fail 3\nℹ skip 7', error: '3 test(s) failed' },
  { name: 'missing mandatory summary', log: 'ℹ pass 120\nℹ skip 7', error: diagnostic, reads: ['summary'] },
  { name: 'too little recorded work', log: 'ℹ pass 97\nℹ fail 0\nℹ skip 2', error: 'executed 99 test(s)' },
  {
    name: 'LCOV report with no closed source record',
    log: 'ℹ pass 120\nℹ fail 0\nℹ skip 0',
    lcov: 'end_of_record\nSF:unfinished.mjs\nLF:4\nLH:4',
    error: 'the lcov report names no files',
  },
  {
    name: 'nonzero process with readable report',
    log: 'ℹ pass 120\nℹ fail 0\nℹ skip 0',
    run: { status: 2, stderr: 'owned stderr' },
    childLog: 'exit 2\nowned child output\nowned stderr',
    output: 'owned child output\nowned stderr',
    error: '0 test(s) failed during the coverage run (exit 2)',
  },
  {
    name: 'signal with readable report',
    log: 'ℹ pass 120\nℹ fail 0\nℹ skip 0',
    run: { status: null, signal: 'SIGTERM' },
    childLog: 'signal SIGTERM\nowned child output',
    error: '0 test(s) failed during the coverage run (signal SIGTERM)',
  },
  {
    name: 'launch error with missing spec report',
    run: { status: null, error: { message: 'launch refused' }, stdout: '', stderr: 'owned launch error' },
    childLog: 'launch refused\nowned launch error',
    reads: ['summary'],
    output: 'owned launch error',
    error: 'the JS test run produced no report',
  },
  {
    name: 'child log write fails before spec report read',
    run: { status: 2 },
    writeError: 'could not write child log',
    childLog: 'exit 2\nowned child output',
    reads: [],
    output: 'owned child output',
    error: 'could not write child log',
  },
]
assert.equal(controllerCases.length, 10)
if (isMainThread) for (const spec of controllerCases) {
  test(`JS summary controller: ${spec.name}`, { timeout: 30000 }, t => runSummaryWorker(t, spec))
} else {
  await observeSummary(workerData, join(tmpdir(), 'owned coverage summary ☃'))
}
