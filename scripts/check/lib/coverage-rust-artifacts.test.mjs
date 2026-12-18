import assert from 'node:assert/strict'
import nodeTest, { mock } from 'node:test'
import childProcess from 'node:child_process'
import fs from 'node:fs'
import { createRequire, syncBuiltinESMExports } from 'node:module'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { pathToFileURL } from 'node:url'
import { isMainThread, parentPort, Worker, workerData } from 'node:worker_threads'
import { parse } from '@babel/parser'

const test = isMainThread ? nodeTest : () => {}
const manifest = createRequire(import.meta.url)('../../../package.json')

test('gate: fast verification includes the artifact scenarios exactly once', () => {
  const command = manifest.scripts['test:check-lib'].split(/\s+/)
  assert.deepEqual(command.slice(0, 2), ['node', '--test'])
  assert.equal(command.filter(path => path === 'scripts/check/lib/coverage-rust-artifacts.test.mjs').length, 1)
})

const controller = join(import.meta.dirname, '../check-coverage.mjs')
const root = resolve(import.meta.dirname, '../../..')
const controllerSource = fs.readFileSync(controller, 'utf8')
const moduleTable = parse(controllerSource, { sourceType: 'module' }).program.body
  .flatMap(statement => statement.type === 'VariableDeclaration' ? statement.declarations : [])
  .find(declaration => declaration.id.type === 'Identifier' && declaration.id.name === 'RUST_MODULES')?.init
assert.equal(moduleTable?.type, 'ObjectExpression')
const modules = moduleTable.properties.map(property => {
  assert.equal(property.type, 'ObjectProperty')
  assert.equal(property.key.type, 'StringLiteral')
  return property.key.value
})
assert.ok(modules.length > 0)
const measurement = JSON.stringify({ data: [{
  totals: { lines: { count: 12000, percent: 100 }, regions: { percent: 100 }, functions: { percent: 100 } },
  files: modules.map(module => ({ filename: join(root, module), summary: { lines: { count: 1, covered: 1, percent: 100 } } })),
}] })

/** Select an owned module or aggregate measurement while preserving the complete report. */
function failingMeasurement(spec) {
  const report = JSON.parse(measurement)
  const summary = spec.moduleFloor ? report.data[0].files[0].summary : report.data[0].totals
  if (spec.regionFloor) summary.regions.percent = 0
  else if (spec.functionFloor) summary.functions.percent = 0
  else summary.lines.percent = 0
  return JSON.stringify(report)
}

/** Intercept report reads after the controller and its dependencies have loaded. */
function mockArtifactRead(events, spec) {
  events.readSpy.mock.mockImplementation(() => {
    events.sequence.push('read')
    if (spec.failure === 'read') throw new Error('report read refused')
    if (spec.failure === 'json') return '{'
    if (spec.failure === 'floor') return failingMeasurement(spec)
    return measurement
  })
}

/** Capture producer attempts and inject one failure at its actual operation boundary. */
function mockArtifactProcess(t, events, spec) {
  t.mock.method(childProcess, 'spawnSync', (...args) => {
    events.sequence.push('child')
    events.children.push(args.slice(0, 2))
    if (spec.failure === 'startup') return { status: null, error: new Error('producer unavailable') }
    return { status: spec.failure === 'child' ? 1 : 0,
      stdout: 'test result: ok. 600 passed\n', stderr: 'child diagnostics' }
  })
  t.mock.method(fs, 'writeFileSync', (...args) => {
    events.sequence.push('write')
    events.writes.push(args)
    if (spec.failure === 'write') throw new Error('log write refused')
  })
  t.mock.method(fs, 'globSync', pattern => {
    if (pattern !== 'tests/*.rs') return []
    events.sequence.push('inventory')
    if (spec.failure === 'inventory') throw new Error('inventory refused')
    mockArtifactRead(events, spec)
    return []
  })
}

/** Capture successful allocation, cleanup and diagnostics without filesystem side effects. */
function mockArtifactLifecycle(t, events, work) {
  t.mock.method(fs, 'mkdtempSync', prefix => {
    events.sequence.push('allocate'); events.allocations.push(prefix); return work
  })
  t.mock.method(fs, 'rmSync', (...args) => { events.sequence.push('cleanup'); events.removals.push(args) })
  t.mock.method(console, 'log', () => {})
  t.mock.method(console, 'error', message => {
    events.errors.push(message)
    events.sequence.push(message.startsWith('(kept:') ? 'retained' : 'error')
  })
}

/** Set or restore retention without converting an absent variable to the string "undefined". */
function setRetention(value) {
  if (value === undefined) delete process.env.VITEST_DEDUP_KEEP_COVERAGE_LOG
  else process.env.VITEST_DEDUP_KEEP_COVERAGE_LOG = value
}

/** Install observations and save all process state that the entry condition uses. */
function enterArtifactContext(t, spec, work) {
  const events = { allocations: [], children: [], writes: [], removals: [], errors: [], sequence: [] }
  events.readSpy = t.mock.method(fs, 'readFileSync')
  const context = { events, argv: process.argv, keep: process.env.VITEST_DEDUP_KEEP_COVERAGE_LOG }
  mockArtifactProcess(t, events, spec)
  mockArtifactLifecycle(t, events, work)
  process.argv = [process.execPath, controller, '--rust']
  setRetention(spec.keep ? '../outside path' : undefined)
  syncBuiltinESMExports()
  process.once('exit', code => {
    const { readSpy, ...observed } = events
    observed.reads = events.reads ?? artifactReads(readSpy, work)
    observed.sequence = [...events.sequence, 'exit']
    parentPort.postMessage({ code, events: observed })
  })
  return context
}

/** Preserve all owned report reads, including ones before the inventory check succeeds. */
function artifactReads(spy, work) {
  return spy.mock.calls.filter(call => call.arguments[0] === join(work, 'rust-cov.json'))
    .map(call => call.arguments)
}

/** Restore both process inputs and the named exports used by already imported modules. */
function leaveArtifactContext(t, context) {
  process.argv = context.argv
  setRetention(context.keep)
  t.mock.restoreAll()
  syncBuiltinESMExports()
}

/** Observe the real entry point without launching Cargo, reading reports or creating directories. */
async function observeArtifacts(t, spec, work) {
  const context = enterArtifactContext(t, spec, work)
  try {
    await import(pathToFileURL(controller).href)
  } catch (cause) {
    throw new Error('coverage controller import failed', { cause })
  } finally {
    context.events.reads = artifactReads(context.events.readSpy, work)
    leaveArtifactContext(t, context)
  }
  return context.events
}

/** Require exactly one private allocation, producer and combined-log write with fixed children. */
function assertArtifactPaths(events, spec, work) {
  assert.equal(events.allocations.length, 1)
  assert.deepEqual(events.allocations, [join(tmpdir(), 'vitest-dedup-cov-rust-')])
  assert.equal(events.children.length, 1)
  assert.equal(events.writes.length, 1)
  assert.equal(events.children[0][0], 'cargo')
  const args = events.children[0][1]
  assert.equal(args.filter(arg => arg === '--output-path').length, 1)
  assert.equal(args[args.indexOf('--output-path') + 1], join(work, 'rust-cov.json'))
  const log = spec.failure === 'startup' ? '' : 'test result: ok. 600 passed\nchild diagnostics'
  assert.deepEqual(events.writes, [[join(work, 'rust-cov.log'), log]])
}

/** Only completed producer, log and inventory checks may reach the deferred report read. */
function assertArtifactReads(events, spec, work) {
  const reads = spec.steps.includes('read') ? [[join(work, 'rust-cov.json'), 'utf8']] : []
  assert.equal(events.reads.length, reads.length)
  assert.deepEqual(events.reads, reads)
}

/** Both successful and failed runs finish their disposition before native termination. */
function assertArtifactCleanup(events, spec, work) {
  assert.equal(events.errors.length, spec.steps.filter(step => step === 'error' || step === 'retained').length)
  assert.deepEqual(events.sequence, [...spec.steps, 'exit'])
  assert.deepEqual(events.removals, spec.keep ? [] : [[work, { recursive: true, force: true }]])
  const kept = events.errors.filter(message => message.startsWith('(kept:'))
  assert.deepEqual(kept, spec.keep
    ? [`(kept: cargo llvm-cov output at ${join(work, 'rust-cov.log')}, report at ${join(work, 'rust-cov.json')})`] : [])
}

const artifactCases = [
  { name: 'success', steps: ['allocate', 'child', 'write', 'inventory', 'read', 'cleanup'] },
  { name: 'retained-success', keep: true, steps: ['allocate', 'child', 'write', 'inventory', 'read', 'retained'] },
]
const failureCases = [
  { failure: 'child', steps: ['child', 'write', 'error'], diagnostic: 'cargo llvm-cov exited 1' },
  { failure: 'startup', steps: ['child', 'write', 'error'], diagnostic: 'failed to start: producer unavailable' },
  { failure: 'write', steps: ['child', 'write'], diagnostic: 'log write refused' },
  { failure: 'inventory', steps: ['child', 'write', 'inventory'], diagnostic: 'inventory refused' },
  { failure: 'read', steps: ['child', 'write', 'inventory', 'read'], diagnostic: 'report read refused' },
  { failure: 'json', steps: ['child', 'write', 'inventory', 'read'], diagnostic: 'no parseable report' },
  { failure: 'floor', steps: ['child', 'write', 'inventory', 'read'], diagnostic: 'rust total lines' },
  { failure: 'floor', name: 'module-floor', moduleFloor: true,
    steps: ['child', 'write', 'inventory', 'read'], diagnostic: 'rust src/' },
  { failure: 'floor', name: 'region-floor', regionFloor: true,
    steps: ['child', 'write', 'inventory', 'read'], diagnostic: 'rust total regions' },
  { failure: 'floor', name: 'function-floor', functionFloor: true,
    steps: ['child', 'write', 'inventory', 'read'], diagnostic: 'rust total functions' },
]
for (const spec of failureCases) for (const keep of [false, true]) {
  artifactCases.push({ ...spec, name: `${keep ? 'retained-' : ''}${spec.name ?? spec.failure}`, keep,
    steps: ['allocate', ...spec.steps, keep ? 'retained' : 'cleanup', 'error',
      ...(spec.failure === 'floor' ? ['error'] : [])] })
}
assert.equal(artifactCases.length, 22)

/** Require the producer failure or completed floor failure, never just any nonzero status. */
function assertArtifactFailure(events, spec) {
  if (!spec.failure) return
  const diagnostics = events.errors.join('\n')
  assert.ok(diagnostics.includes(spec.diagnostic), diagnostics)
  const incomplete = diagnostics.includes('could not complete a measurement')
  assert.equal(incomplete, spec.failure !== 'floor')
  if (spec.failure === 'floor') assert.ok(events.errors.includes('\nFAIL: coverage gate'))
}

/** Judge captured operations in the parent after the worker really terminated. */
function assertArtifactExit({ observed, code, completed, failure }, spec, work) {
  if (failure) throw failure
  assert.equal(code, spec.failure ? 1 : 0)
  assert.ok(observed, 'missing native exit observations')
  assert.equal(observed.code, code)
  if (!spec.failure) assert.ok(completed, 'missing assertion completion')
  assertArtifactPaths(observed.events, spec, work)
  assertArtifactReads(observed.events, spec, work)
  assertArtifactCleanup(observed.events, spec, work)
  assertArtifactFailure(observed.events, spec)
}

/** Isolate one canonical controller instance per case and retain a bounded failure diagnostic. */
function runArtifactWorker(t, spec, work) {
  return new Promise((resolveWorker, rejectWorker) => {
    const worker = new Worker(import.meta.filename, { workerData: { spec, work }, stdout: true, stderr: true })
    let output = '', failure, observed, completed = false
    const capture = chunk => { output = (output + chunk).slice(-4000) }
    worker.stdout.on('data', capture)
    worker.stderr.on('data', capture)
    worker.once('error', error => { failure = error })
    worker.on('message', message => {
      if (message === 'artifacts-checked') completed = true
      else {
        if (observed) failure = new Error('duplicate native exit observations')
        observed = message
      }
    })
    worker.once('exit', code => {
      try {
        assertArtifactExit({ observed, code, completed, failure }, spec, work)
        resolveWorker()
      } catch (cause) {
        rejectWorker(new Error(`artifact worker exited ${code}\n${output}`, { cause }))
      }
    })
    t.after(() => worker.terminate())
  })
}

if (isMainThread) for (const [index, spec] of artifactCases.entries()) {
  test(`Rust artifacts: ${spec.name}`, { timeout: 120_000 }, t => {
    return runArtifactWorker(t, spec, join(tmpdir(), 'owned coverage \u2603', `run-${index}`))
  })
} else {
  const { spec, work } = workerData
  await observeArtifacts({ mock }, spec, work)
  parentPort.postMessage('artifacts-checked')
}
