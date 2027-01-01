import assert from 'node:assert/strict'
import test from 'node:test'
import { spawnSync } from 'node:child_process'
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { REQUIRED_RULES, validateSmoke } from './check-fixture-smoke.mjs'

/** A report at the exact floors; every rule has independently named evidence. */
const report = () => ({ schemaVersion: '0.2', filesAnalyzed: 1175, testsAnalyzed: 5715,
  findings: Array.from({ length: 1405 }, (_, n) => ({ rule: REQUIRED_RULES[n % REQUIRED_RULES.length] })) })

test('the independent smoke guard accepts exact work floors and all eight default rules', () => {
  assert.equal(REQUIRED_RULES.length, 8)
  assert.match(validateSmoke(report()), /findings: 1405, tests: 5715, files: 1175/)
  for (const [field, value] of [['filesAnalyzed', 1174], ['testsAnalyzed', 5714], ['findings', report().findings.slice(1)]]) {
    assert.throws(() => validateSmoke({ ...report(), [field]: value }), /only/)
  }
})

test('wrong-typed counts and findings cannot turn floor comparisons into silent success', () => {
  for (const field of ['filesAnalyzed', 'testsAnalyzed']) {
    for (const value of [undefined, NaN, null, -1, 1.5, '7144', Infinity]) {
      assert.throws(() => validateSmoke({ ...report(), [field]: value }), new RegExp(field))
    }
  }
  assert.throws(() => validateSmoke({ ...report(), schemaVersion: undefined }), /schemaVersion/)
  assert.throws(() => validateSmoke({ ...report(), findings: {} }), /findings/)
  for (const finding of [null, {}, { rule: '' }, { rule: 2 }]) {
    assert.throws(() => validateSmoke({ ...report(), findings: [finding] }), /findings\[0\]/)
  }
})

test('a whole missing rule fails even when all population floors and rule counts still pass', () => {
  for (const missing of REQUIRED_RULES) {
    const fixture = report()
    fixture.findings = fixture.findings.map(finding => finding.rule === missing ? { rule: 'unrelated-rule' } : finding)
    assert.equal(new Set(fixture.findings.map(finding => finding.rule)).size, 8)
    assert.throws(() => validateSmoke(fixture), new RegExp(`lost rule ${missing}`))
  }
})

test('the CLI reads its named report and propagates validation failures', t => {
  const root = mkdtempSync(join(tmpdir(), 'fixture-smoke-'))
  t.after(() => rmSync(root, { recursive: true, force: true }))
  const file = join(root, 'owned.json')
  const script = fileURLToPath(new URL('./check-fixture-smoke.mjs', import.meta.url))
  const run = () => spawnSync(process.execPath, [script, file], { cwd: root, encoding: 'utf8', timeout: 30_000 })
  writeFileSync(file, JSON.stringify(report()))
  const valid = run()
  assert.ifError(valid.error)
  assert.equal(valid.status, 0, valid.stderr)
  assert.match(valid.stdout, /findings: 1405/)
  writeFileSync(file, JSON.stringify({ ...report(), testsAnalyzed: 5714 }))
  const invalid = run()
  assert.equal(invalid.status, 1)
  assert.match(invalid.stderr, /5714.*testsAnalyzed/)
})
