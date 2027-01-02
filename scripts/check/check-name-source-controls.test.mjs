import assert from 'node:assert/strict'
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import test from 'node:test'
import { NAME_SOURCES, namesFrom, runCli } from './check-name-leak.mjs'

/** Both name inventories and all sixty listed documents belong to this fixture. */
function inventories(manifest, watchlist, body) {
  const root = mkdtempSync(join(tmpdir(), 'name-source-controls-'))
  const write = (path, content) => {
    const full = join(root, path)
    mkdirSync(dirname(full), { recursive: true })
    writeFileSync(full, content)
  }
  write(NAME_SOURCES[0], JSON.stringify(manifest))
  write(NAME_SOURCES[1], watchlist)
  const files = Array.from({ length: 60 }, (_, index) => `docs/owned-${index}.md`)
  for (const file of files) write(file, 'Ordinary project instructions.\n')
  try { body(root, () => files.join('\0')) }
  finally { rmSync(root, { recursive: true, force: true }) }
}

for (const cell of ['owner/project', '`owner/project`', '[owner/project]', '[`owner/project`]']) {
  test(`the watchlist reads its supported repository cell ${cell}`, () => {
    inventories({}, `| ${cell} | notes |\n`, root => {
      assert.deepEqual([...namesFrom(root).slugs], ['owner/project'])
    })
  })
}

test('absent projects and non-string repository fields are empty inventories, not crashes', () => {
  for (const manifest of [{}, { projects: [{ repo: 3 }, null, {}] }]) {
    inventories(manifest, '| Repository | Notes |\n', (root, run) => {
      assert.equal(namesFrom(root).slugs.size, 0)
      const result = runCli([], { root, run })
      assert.equal(result.status, 1)
      assert.match(result.lines.join('\n'), /found no repository slugs/)
    })
  }
})

test('the singular census reports one repository after scanning real documents', () => {
  inventories({ projects: [{ repo: 'owner/inventory-widget' }] }, '', (root, run) => {
    const result = runCli([], { root, run })
    assert.equal(result.status, 0, result.lines.join('\n'))
    assert.match(result.lines.join('\n'), /1 benchmark repository \(/)
    assert.match(result.lines.join('\n'), /scanned 60 tracked text file\(s\)/)
  })
})
