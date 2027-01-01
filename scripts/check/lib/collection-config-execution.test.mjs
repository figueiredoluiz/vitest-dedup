import assert from 'node:assert/strict'
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { pathToFileURL } from 'node:url'
import test from 'node:test'
import { configSource } from './collection-oracle.mjs'

/** Load the unmodified generated module through Node's ESM loader. */
async function generated(root, name) {
  const path = join(root, `${name}.generated.mjs`)
  writeFileSync(path, configSource(root, join(root, 'cache')))
  return (await import(pathToFileURL(path).href)).default
}

test('the generated default config loads and supplies the ordinary collection contract', async () => {
  const root = mkdtempSync(join(tmpdir(), 'oracle-config-execution-'))
  try {
    const config = await generated(root, 'plain')
    assert.equal(config.test.root, root)
    assert.equal(config.test.dir, root)
    assert.deepEqual(config.test.include, ['**/*.{test,spec}.?(c|m)[jt]s?(x)'])
    assert.deepEqual(config.test.exclude, ['**/node_modules/**', '**/target/**'])
    assert.equal(config.test.fsModuleCache, false)
    assert.equal(config.test.includeTaskLocation, true)
    assert.match(config.test.runner, /collection-probe-runner\.mjs$/)
    assert.equal(config.plugins.length, 1)
    assert.equal(config.plugins[0].length, 2)
  } finally { rmSync(root, { recursive: true, force: true }) }
})

test('loading the generated wrapper retains user settings and instruments each inline project', async () => {
  const root = mkdtempSync(join(tmpdir(), 'oracle-config-project-execution-'))
  try {
    writeFileSync(join(root, 'vitest.config.mjs'), `export default async ({ mode }) => ({
      test: { name: mode, include: ['owned/**/*.test.ts'], globals: true,
        projects: [{ test: { name: 'child', include: ['child/*.test.ts'], globals: false } }] }
    })`)
    const config = await generated(root, 'wrapped')
    assert.equal(config.test.name, 'test')
    assert.equal(config.test.globals, true)
    assert.deepEqual(config.test.include, ['owned/**/*.test.ts'])
    assert.equal(config.test.projects.length, 1)
    const project = config.test.projects[0]
    assert.equal(project.test.name, 'child')
    assert.equal(project.test.globals, false)
    assert.deepEqual(project.test.include, ['child/*.test.ts'])
    assert.equal(project.test.runner, config.test.runner)
    assert.equal(project.test.fsModuleCache, false)
    assert.equal(project.plugins[0].length, 2)
  } finally { rmSync(root, { recursive: true, force: true }) }
})
