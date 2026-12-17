import assert from 'node:assert/strict'
import test from 'node:test'
import { createRequire } from 'node:module'
import { rustCoverageData } from './coverage-rust-report.mjs'
import { hookCommands, rustChanged } from '../../dev/verify.mjs'

const manifest = createRequire(import.meta.url)('../../../package.json')

/** Build the producer's smallest report with an integer source-population count. */
function reportWith(count) {
  return { data: [{ totals: { lines: { count } }, files: [] }] }
}

test('valid reports retain their original data and leave population floors to the controller', () => {
  const counts = [-1, 0, 12_000, Number.MAX_SAFE_INTEGER + 1]
  assert.equal(counts.length, 4)
  for (const count of counts) {
    const report = reportWith(count)
    assert.equal(rustCoverageData(report), report.data[0])
    assert.equal(report.data[0].totals.lines.count, count)
  }
})

test('the first data entry is authoritative and later entries cannot repair it', () => {
  const first = reportWith(12_000).data[0]
  assert.equal(rustCoverageData({ data: [first, {}] }), first)
  assert.throws(() => rustCoverageData({ data: [{}, first] }), /no totals or file list/)
})

test('missing report populations cannot become an empty successful measurement', () => {
  const reports = [{}, { data: [] }, { data: null }, { data: [null] }]
  assert.equal(reports.length, 4)
  for (const report of reports) {
    assert.throws(() => rustCoverageData(report), /no totals or file list; nothing was measured/)
  }
})

test('both totals and an array of measured files are required', () => {
  const entries = [{ files: [] }, { totals: null, files: [] }, { totals: {} }, { totals: {}, files: {} }]
  assert.equal(entries.length, 4)
  for (const entry of entries) {
    assert.throws(() => rustCoverageData({ data: [entry] }), /no totals or file list/)
  }
})

test('absent line counts fail before undefined can silently satisfy a population floor', () => {
  assert.equal(undefined < 12_000, false)
  assert.throws(() => rustCoverageData({ data: [{ totals: {}, files: [] }] }), {
    message: 'the llvm-cov report\'s totals.lines.count is undefined, not an integer; this gate and cargo-llvm-cov disagree about the report schema',
  })
  assert.throws(() => rustCoverageData({ data: [{ totals: { lines: null }, files: [] }] }), /not an integer/)
})

test('a present count must be an integer without coercion', () => {
  const counts = [undefined, null, '12000', 12_000.5, NaN, Infinity]
  assert.equal(counts.length, 6)
  for (const count of counts) {
    assert.throws(() => rustCoverageData(reportWith(count)), /not an integer/)
  }
})

test('percentage and file completeness remain separate downstream checks', () => {
  const report = reportWith(12_000)
  assert.equal(rustCoverageData(report).totals.lines.percent, undefined)
  assert.deepEqual(rustCoverageData(report).files, [])
  assert.throws(() => rustCoverageData(null), TypeError)
})

test('Rust report schema changes retain native coverage in push validation', () => {
  const helper = 'scripts/check/lib/coverage-rust-report.mjs'
  assert.equal(rustChanged([helper]), true)
  const steps = hookCommands('pre-push', [helper]).map(step => step.join(' '))
  assert.equal(steps.filter(step => step === 'npm run check:coverage:rust').length, 1)
  assert.equal(steps.includes('cargo test --all-targets --all-features --locked'), false)
  assert.equal(rustChanged(['scripts/check/lib/coverage-rust-report.test.mjs', 'scripts/check/lib/title-cases.mjs']), false)
})

test('fast library checks register the Rust report schema assertions', () => {
  const command = manifest.scripts['test:check-lib'].split(/\s+/)
  assert.equal(command[0], 'node')
  assert.equal(command[1], '--test')
  assert.equal(command.filter(path => path === 'scripts/check/lib/coverage-rust-report.test.mjs').length, 1)
})
