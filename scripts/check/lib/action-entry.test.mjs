import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import test from 'node:test'

test('the real Action entry point publishes an operational exit when input validation throws', t => {
  const root = mkdtempSync(join(tmpdir(), 'action-entry-'))
  t.after(() => rmSync(root, { recursive: true, force: true }))
  const output = join(root, 'outputs')
  writeFileSync(output, '')
  const env = Object.fromEntries(Object.entries(process.env).filter(([name]) => !name.toUpperCase().startsWith('INPUT_')))
  const result = spawnSync(process.execPath, [fileURLToPath(new URL('../../../.github/actions/vitest-dedup/index.js', import.meta.url))], {
    cwd: root, encoding: 'utf8', timeout: 30_000, maxBuffer: 1024 * 1024,
    env: { ...env, INPUT_GLOBALS: 'invalid', VITEST_DEDUP_BINARY: join(root, 'must-not-run'), GITHUB_OUTPUT: output },
  })
  assert.equal(result.status, 2, result.stderr)
  assert.match(result.stdout, /::error::vitest-dedup action: invalid globals input/)
  assert.equal(result.stderr, '')
  assert.match(readFileSync(output, 'utf8'), /^exit-code<<(vitest_dedup_[^\n]+)\n2\n\1\n$/)
})
