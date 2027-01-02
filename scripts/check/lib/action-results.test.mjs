import assert from 'node:assert/strict'
import test from 'node:test'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { isValidReportShape, runAction } from '../../../.github/actions/vitest-dedup/index.js'

test('report counters are non-negative safe integers while older optional fields remain compatible', () => {
  const report = { schemaVersion: '0.1', testsAnalyzed: 0, filesAnalyzed: 0, findings: [] }
  assert.equal(isValidReportShape(report), true)
  assert.equal(isValidReportShape({ ...report, testsAnalyzed: Number.MAX_SAFE_INTEGER }), true)
  for (const key of ['testsAnalyzed', 'filesAnalyzed']) {
    for (const value of [-1, 0.5, NaN, Infinity, -Infinity, Number.MAX_SAFE_INTEGER + 1]) {
      assert.equal(isValidReportShape({ ...report, [key]: value }), false, `${key}: ${value}`)
    }
  }
})

/** Own every report and executable; capture annotations without changing analyzer behavior. */
function fixture(t) {
  const root = mkdtempSync(join(tmpdir(), 'action-results-'))
  t.after(() => rmSync(root, { force: true, recursive: true }))
  mkdirSync(join(root, 'reports'))
  const report = join(root, 'reports/vitest-dedup.json')
  const html = join(root, 'reports/vitest-dedup.html')
  const output = join(root, 'outputs')
  writeFileSync(output, '')
  const logs = []
  t.mock.method(console, 'log', (...parts) => logs.push(parts.join(' ')))
  const binary = join(root, 'owned.mjs')
  const run = (source, inputs = {}) => {
    if (source !== null) writeFileSync(binary, `#!${process.execPath}\n${source}`, { mode: 0o755 })
    return runAction({ cwd: root, env: { VITEST_DEDUP_BINARY: binary, GITHUB_OUTPUT: output, ...inputs } })
  }
  return { report, html, logs, run, outputs: () => Object.fromEntries(
    [...readFileSync(output, 'utf8').matchAll(/^([^<\n]+)<<([^\n]+)\n([\s\S]*?)\n\2$/gm)]
      .map(match => [match[1], match[3]]),
  ) }
}

test('a spawn failure publishes only the operational exit and names the failure', async t => {
  const f = fixture(t)
  assert.equal(await f.run(null), 2)
  assert.deepEqual(f.outputs(), { 'exit-code': '2' })
  assert.ok(f.logs.some(line => line.includes('failed to start') && line.includes('owned.mjs')))
})

test('a signal is operational even when the child produced a valid report', { skip: process.platform === 'win32' ? 'POSIX signal termination' : false }, async t => {
  const f = fixture(t)
  const report = { schemaVersion: '0.1', testsAnalyzed: 1, filesAnalyzed: 1, incomplete: false, findings: [] }
  const source = `import {writeFileSync} from 'node:fs'; writeFileSync(${JSON.stringify(f.report)}, ${JSON.stringify(JSON.stringify(report))}); process.kill(process.pid, 'SIGTERM');`
  assert.equal(await f.run(source), 2)
  assert.equal(f.outputs()['exit-code'], '2')
  assert.equal(f.outputs().findings, '0')
  assert.ok(f.logs.some(line => line.includes('terminated by signal SIGTERM')))
})

test('stale HTML is removed before an unsuccessful run and never published', { skip: process.platform === 'win32' ? 'POSIX executable fixture' : false }, async t => {
  const f = fixture(t)
  writeFileSync(f.html, 'stale html')
  assert.equal(await f.run('process.exit(1);', { INPUT_REPORTERS: 'html' }), 1)
  assert.equal(existsSync(f.html), false)
  assert.deepEqual(f.outputs(), { 'exit-code': '1' })
  assert.ok(f.logs.some(line => line.includes('::warning::') && line.includes('no report was found')))
})

test('an incomplete fresh report publishes its counts and a visible uncertainty warning', { skip: process.platform === 'win32' ? 'POSIX executable fixture' : false }, async t => {
  const f = fixture(t)
  const report = { schemaVersion: '0.1', testsAnalyzed: 2, filesAnalyzed: 1, incomplete: true, findings: [] }
  const source = `import {writeFileSync} from 'node:fs'; writeFileSync(${JSON.stringify(f.report)}, ${JSON.stringify(JSON.stringify(report))});`
  assert.equal(await f.run(source), 0)
  assert.equal(f.outputs().incomplete, 'true')
  assert.equal(f.outputs()['tests-analyzed'], '2')
  assert.ok(f.logs.some(line => line.includes('::warning::') && line.includes('incomplete=true')))
})
