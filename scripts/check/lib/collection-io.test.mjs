import assert from 'node:assert/strict'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import test from 'node:test'
import { collectWithAnalyzer, collectWithVitest, vitestInstallError } from './collection-oracle.mjs'

/** Own the installed-package metadata and child programs without loading external packages. */
function project(body) {
  const root = mkdtempSync(join(tmpdir(), 'collection-io-'))
  const packageDir = join(root, 'node_modules', 'vitest')
  mkdirSync(packageDir, { recursive: true })
  writeFileSync(join(root, 'package.json'), JSON.stringify({ devDependencies: { vitest: '5.1.2' } }))
  writeFileSync(join(packageDir, 'package.json'), JSON.stringify({ version: '5.1.2' }))
  try { return body(root, packageDir) }
  finally { rmSync(root, { recursive: true, force: true }) }
}

/** The child records its actual temporary paths so cleanup is observable after success or failure. */
function collector(root, packageDir, { status = 0, listed = [], refusal = false } = {}) {
  const marker = join(root, 'invocation.json')
  writeFileSync(join(packageDir, 'vitest.mjs'), `
    import { writeFileSync } from 'node:fs'
    import { dirname, join } from 'node:path'
    const config = process.argv[process.argv.indexOf('--config') + 1]
    const output = process.env.VITEST_DEDUP_ORACLE_OUT
    writeFileSync(${JSON.stringify(marker)}, JSON.stringify({ config, output }))
    const listed = process.argv.find(arg => arg.startsWith('--json=')).slice(7)
    writeFileSync(listed, JSON.stringify(${JSON.stringify(listed.map(file => ({ file: join(root, file) })))}))
    ${refusal ? "writeFileSync(join(dirname(config), 'refused'), 'owned project is unsupported')" : ''}
    console.error('owned collection diagnostic')
    process.exit(${status})
  `)
  return () => {
    const paths = JSON.parse(readFileSync(marker, 'utf8'))
    assert.equal(existsSync(dirname(paths.config)), false, 'the temporary collection directory was removed')
    assert.equal(existsSync(paths.output), false, 'the probe output was removed with it')
  }
}

test('a successful empty collection is a result and removes its temporary workspace', () => project((root, pkg) => {
  const cleaned = collector(root, pkg)
  assert.equal(collectWithVitest(root, '.').size, 0)
  cleaned()
}))

test('a failed empty collection preserves its diagnostic and always cleans up', () => project((root, pkg) => {
  const cleaned = collector(root, pkg, { status: 2 })
  assert.throws(() => collectWithVitest(root, '.'), /collected nothing.*exit 2[\s\S]*owned collection diagnostic/)
  cleaned()
}))

test('listed files keep an unprobed result even when the child exits nonzero', () => project((root, pkg) => {
  const cleaned = collector(root, pkg, { status: 2, listed: ['case.test.ts'] })
  const result = collectWithVitest(root, '.')
  assert.deepEqual([...result.keys()], ['case.test.ts'])
  assert.equal(result.get('case.test.ts').unprobed, true)
  cleaned()
}))

test('an unsupported project refusal wins over an otherwise successful child', () => project((root, pkg) => {
  const cleaned = collector(root, pkg, { refusal: true })
  assert.throws(() => collectWithVitest(root, '.'), /probe cannot reach a project config[\s\S]*owned project is unsupported/)
  cleaned()
}))

test('a missing dependency pin cannot be mistaken for a matching installed package', () => project((root) => {
  assert.equal(vitestInstallError(root), null)
  writeFileSync(join(root, 'package.json'), '{}')
  assert.match(vitestInstallError(root), /package.json pins.*npm ci/)
}))

test('the analyzer collection wrapper runs its real child and returns the title view', () => project((root) => {
  const record = { type: 'test', path: 'case.test.ts', title: 'owned title', comparisonKeys: { name: 'proved' } }
  writeFileSync(join(root, 'index.js'), `console.log(${JSON.stringify(JSON.stringify(record))})`)
  const result = collectWithAnalyzer(process.execPath, root, '.')
  assert.deepEqual([...result.tests], [['case.test.ts', ['owned title']]])
  assert.equal(result.hooks.size, 0)
  assert.equal(result.excluded.size, 0)
}))
