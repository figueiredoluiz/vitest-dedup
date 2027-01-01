import assert from 'node:assert/strict'
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'
import { measure, resolveJscpd } from './duplication-measure.mjs'

const valid = () => ({ statistics: { formats: { rust: {
  total: { lines: 10, tokens: 50, sources: 1, duplicatedLines: 0, clones: 0, percentage: 0 },
  sources: { 'a.rs': { lines: 10 } },
} } }, duplicates: [] })

/** Use a real child process and report file; only the external tokenizer is a stand-in. */
function withScanner(body) {
  const root = mkdtempSync(join(tmpdir(), 'duplication-process-'))
  const script = join(root, 'scanner.mjs')
  writeFileSync(script, `import { mkdirSync, readFileSync, writeFileSync } from 'node:fs'
    import { join } from 'node:path'
    if (process.argv.includes('--version')) { console.log(process.argv[2]); process.exit(0) }
    const out = process.argv[process.argv.indexOf('--output') + 1]
    mkdirSync(out, { recursive: true })
    const mode = JSON.parse(readFileSync(${JSON.stringify(join(root, 'mode.json'))}, 'utf8'))
    if (mode.report !== undefined) writeFileSync(join(out, 'jscpd-report.json'), mode.raw ?? JSON.stringify(mode.report))
    console.log('owned scanner output')
    console.error('owned scanner diagnostic')
    process.exit(mode.status ?? 0)
  `)
  mkdirSync(join(root, 'sample'))
  const attempt = (version) => ({ command: process.execPath, argv: [script, version] })
  const run = (report, overrides = {}) => {
    writeFileSync(join(root, 'mode.json'), JSON.stringify({ report, ...overrides }))
    return measure(attempt('unused'), { id: 'sample', format: 'rust' }, root, join(root, 'log'))
  }
  try { body({ attempt, run, root }) }
  finally { rmSync(root, { recursive: true, force: true }) }
}

test('version resolution skips failed and wrong versions and accepts only the pinned tool', () => {
  withScanner(({ attempt }) => {
    const missing = { command: join(tmpdir(), 'missing-owned-jscpd-executable'), argv: [] }
    const correct = attempt('4.0.5')
    assert.equal(resolveJscpd([missing, attempt('4.0.4'), correct]), correct)
    assert.throws(() => resolveJscpd([attempt('4.0.4')]), /could not obtain jscpd 4\.0\.5/)
  })
})

test('measurement returns actual report statistics, clones and captured process output', () => {
  withScanner(({ run, root }) => {
    const report = valid()
    assert.deepEqual(run(report), { total: report.statistics.formats.rust.total,
      sources: report.statistics.formats.rust.sources, clones: [] })
    // Successful stdout is captured; the failure control below independently retains stderr.
    assert.match(readFileSync(join(root, 'log'), 'utf8'), /owned scanner output/)
  })
})

test('a scanner failure, absent report and malformed report each refuse a measurement', () => {
  withScanner(({ run }) => {
    assert.throws(() => run(valid(), { status: 2 }), /exited 2[\s\S]*owned scanner diagnostic/)
    assert.throws(() => run(valid(), { raw: '{' }), /no parseable report/)
    // Remove report creation by starting this control in its own fresh directory below.
  })
  withScanner(({ run }) => assert.throws(() => run(undefined), /no parseable report/))
})

for (const field of ['lines', 'tokens', 'sources', 'duplicatedLines', 'clones']) {
  test(`measurement validates ${field} before comparing any ratio or work floor`, () => {
    withScanner(({ run }) => {
      for (const bad of [-1, 0.5, '1', null, undefined]) {
        const report = valid()
        report.statistics.formats.rust.total[field] = bad
        assert.throws(() => run(report), new RegExp(`total .${field}. is not a non-negative integer`))
      }
    })
  })
}

test('percentage range, missing format and inconsistent duplicated-line counts fail closed', () => {
  withScanner(({ run }) => {
    for (const bad of [-1, 101, '0', null, undefined]) {
      const report = valid()
      report.statistics.formats.rust.total.percentage = bad
      assert.throws(() => run(report), /percentage.*not within 0\.\.100/)
    }
    assert.throws(() => run({ statistics: { formats: {} } }), /no statistics for format/)
    const report = valid()
    report.statistics.formats.rust.total.duplicatedLines = 11
    assert.throws(() => run(report), /cannot both be true/)
  })
})
