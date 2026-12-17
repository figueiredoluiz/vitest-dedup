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

/** Intercept report reads after the controller and its dependencies have loaded. */
function mockArtifactRead(events) {
  events.readSpy.mock.mockImplementation(() => {
    events.sequence.push('read')
    return measurement
  })
}

/** Capture one successful producer and the artifact operations that follow it. */
function mockArtifactProcess(t, events) {
  t.mock.method(childProcess, 'spawnSync', (...args) => {
    events.sequence.push('child')
    events.children.push(args)
    return { status: 0,
      stdout: 'test result: ok. 600 passed\n', stderr: 'child diagnostics' }
  })
  t.mock.method(fs, 'writeFileSync', (...args) => {
    events.sequence.push('write')
    events.writes.push(args)
  })
  t.mock.method(fs, 'globSync', pattern => {
    if (pattern !== 'tests/*.rs') return []
    events.sequence.push('inventory')
    mockArtifactRead(events)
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
    if (message.startsWith('(kept:')) events.sequence.push('retained')
  })
}

/** Set or restore retention without converting an absent variable to the string "undefined". */
function setRetention(value) {
  if (value === undefined) delete process.env.VITEST_DEDUP_KEEP_COVERAGE_LOG
  else process.env.VITEST_DEDUP_KEEP_COVERAGE_LOG = value
}

/** Install observations and save all process state that the entry condition uses. */
function enterArtifactContext(t, spec, work) {
  const events = { allocations: [], children: [], writes: [], reads: [], removals: [], errors: [], sequence: [] }
  events.readSpy = t.mock.method(fs, 'readFileSync')
  const context = { events, argv: process.argv, keep: process.env.VITEST_DEDUP_KEEP_COVERAGE_LOG }
  mockArtifactProcess(t, events)
  mockArtifactLifecycle(t, events, work)
  process.argv = [process.execPath, controller, '--rust']
  setRetention(spec.keep ? '../outside path' : undefined)
  syncBuiltinESMExports()
  return context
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
    context.events.reads = context.events.readSpy.mock.calls
      .filter(call => call.arguments[0] === join(work, 'rust-cov.json')).map(call => call.arguments)
    leaveArtifactContext(t, context)
  }
  return context.events
}

/** Require exactly one private allocation, producer and combined-log write with fixed children. */
function assertArtifactPaths(events, work) {
  assert.equal(events.allocations.length, 1)
  assert.deepEqual(events.allocations, [join(tmpdir(), 'vitest-dedup-cov-rust-')])
  assert.equal(events.children.length, 1)
  assert.equal(events.writes.length, 1)
  assert.equal(events.children[0][0], 'cargo')
  const args = events.children[0][1]
  assert.equal(args.filter(arg => arg === '--output-path').length, 1)
  assert.equal(args[args.indexOf('--output-path') + 1], join(work, 'rust-cov.json'))
  assert.deepEqual(events.writes, [[join(work, 'rust-cov.log'), 'test result: ok. 600 passed\nchild diagnostics']])
}

/** Only completed producer, log and inventory checks may reach the deferred report read. */
function assertArtifactReads(events, work) {
  const reads = [[join(work, 'rust-cov.json'), 'utf8']]
  assert.equal(events.reads.length, reads.length)
  assert.deepEqual(events.reads, reads)
}

/** Successful runs remove their allocation unless explicit retention preserves it. */
function assertArtifactCleanup(events, spec, work) {
  assert.equal(events.errors.length, spec.keep ? 1 : 0)
  assert.deepEqual(events.sequence, spec.steps)
  assert.deepEqual(events.removals, spec.keep ? [] : [[work, { recursive: true, force: true }]])
  const kept = events.errors.filter(message => message.startsWith('(kept:'))
  assert.deepEqual(kept, spec.keep
    ? [`(kept: cargo llvm-cov output at ${join(work, 'rust-cov.log')}, report at ${join(work, 'rust-cov.json')})`] : [])
}

const artifactCases = [
  { name: 'success', steps: ['allocate', 'child', 'write', 'inventory', 'read', 'cleanup'] },
  { name: 'retained-success', keep: true, steps: ['allocate', 'child', 'write', 'inventory', 'read', 'retained'] },
]
assert.equal(artifactCases.length, 2)

/** Isolate one canonical controller instance per case and retain a bounded failure diagnostic. */
function runArtifactWorker(t, spec, work) {
  return new Promise((resolveWorker, rejectWorker) => {
    const worker = new Worker(import.meta.filename, { workerData: { spec, work }, stdout: true, stderr: true })
    let output = '', failure, completed = false
    const capture = chunk => { output = (output + chunk).slice(-4000) }
    worker.stdout.on('data', capture)
    worker.stderr.on('data', capture)
    worker.once('error', error => { failure = error })
    worker.once('message', message => { completed = message === 'artifacts-checked' })
    worker.once('exit', code => {
      if (code === 0 && completed) resolveWorker()
      else rejectWorker(failure ?? new Error(`artifact worker exited ${code} before assertion completion\n${output}`))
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
  const events = await observeArtifacts({ mock }, spec, work)
  assertArtifactPaths(events, work)
  assertArtifactReads(events, work)
  assertArtifactCleanup(events, spec, work)
  parentPort.postMessage('artifacts-checked')
}
