import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { mkdtempSync, readFileSync, rmSync, writeFileSync, existsSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'
import test from 'node:test'

const controller = fileURLToPath(new URL('../../scripts/release/check-recovery-release.mjs', import.meta.url))

/** Execute the real entry point while replacing only the external GitHub CLI response. */
function runCli(t, { reply = JSON.stringify({ tagName: 'v0.2.0', isDraft: false }), failure, repository = true } = {}) {
  const root = mkdtempSync(join(tmpdir(), 'recovery cli #-'))
  t.after(() => rmSync(root, { force: true, recursive: true }))
  const preload = join(root, 'provider.mjs'), calls = join(root, 'calls.json')
  writeFileSync(preload, `
    import assert from 'node:assert/strict';
    import cp from 'node:child_process';
    import {writeFileSync} from 'node:fs';
    import {syncBuiltinESMExports} from 'node:module';
    cp.execFileSync = (command, args, options) => {
      assert.equal(command, 'gh');
      assert.deepEqual(args, ['release', 'view', 'v0.2.0', '--repo', 'owner/project', '--json', 'tagName,isDraft']);
      assert.deepEqual(options, {encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe']});
      writeFileSync(${JSON.stringify(calls)}, JSON.stringify({command, args}));
      if (${JSON.stringify(failure)} !== undefined) throw new Error(${JSON.stringify(failure)});
      return ${JSON.stringify(reply)};
    };
    syncBuiltinESMExports();
  `)
  const env = { ...process.env, GH_REPO: 'owner/project', RELEASE_TAG: 'v0.2.0' }
  if (!repository) delete env.GH_REPO
  const result = spawnSync(process.execPath, ['--import', pathToFileURL(preload).href, controller], {
    cwd: root, env, encoding: 'utf8', timeout: 30_000, maxBuffer: 1024 * 1024,
  })
  return { ...result, calls: existsSync(calls) ? JSON.parse(readFileSync(calls, 'utf8')) : null }
}

test('the recovery CLI verifies the matching published release through the expected provider call', t => {
  const result = runCli(t)
  assert.equal(result.status, 0, result.stderr)
  assert.equal(result.stdout.trim(), 'Verified existing GitHub Release v0.2.0.')
  assert.equal(result.stderr, '')
  assert.equal(result.calls.command, 'gh')
})

test('the recovery CLI refuses a missing repository before calling its provider', t => {
  const result = runCli(t, { repository: false })
  assert.equal(result.status, 1)
  assert.match(result.stderr, /GH_REPO is required/)
  assert.equal(result.calls, null)
  assert.equal(result.stdout, '')
})

for (const [label, options, diagnostic] of [
  ['provider failure', { failure: 'owned provider refusal' }, /owned provider refusal/],
  ['invalid JSON', { reply: '{' }, /npm recovery release check failed/],
  ['different tag', { reply: JSON.stringify({ tagName: 'v0.1.0', isDraft: false }) }, /matching published/],
  ['draft release', { reply: JSON.stringify({ tagName: 'v0.2.0', isDraft: true }) }, /matching published/],
]) {
  test(`the recovery CLI fails closed on ${label}`, t => {
    const result = runCli(t, options)
    assert.equal(result.status, 1)
    assert.match(result.stderr, diagnostic)
    assert.equal(result.stdout, '')
    assert.equal(result.calls.command, 'gh')
  })
}
