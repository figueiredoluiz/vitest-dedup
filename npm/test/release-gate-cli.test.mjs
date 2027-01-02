import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'
import test from 'node:test'

const root = fileURLToPath(new URL('../../', import.meta.url))

test('the version gate executes its CLI adapter and refuses an inconsistent release identity', () => {
  const run = extra => spawnSync(process.execPath, ['scripts/release/check-release-version.mjs'], {
    cwd: root, encoding: 'utf8', timeout: 30_000,
    env: { ...process.env, EXPECTED_VERSION: '', RELEASE_TAG: '', ...extra },
  })
  const valid = run({})
  assert.ifError(valid.error)
  assert.equal(valid.status, 0, valid.stderr)
  assert.match(valid.stdout, /version.*checked|version.*agree|checks/i)
  const invalid = run({ EXPECTED_VERSION: '0.0.0-owned-invalid' })
  assert.equal(invalid.status, 1)
  assert.match(invalid.stderr, /but the release is 0\.0\.0-owned-invalid/)
})

/** Run the actual CLI with a controlled external npm version, on any supported developer runtime. */
function trustedPublishingCli(t, version) {
  const directory = mkdtempSync(join(tmpdir(), 'trusted-publishing-'))
  t.after(() => rmSync(directory, { recursive: true, force: true }))
  const preload = join(directory, 'provider.mjs'), calls = join(directory, 'calls.json')
  writeFileSync(preload, `
    import cp from 'node:child_process';
    import { writeFileSync } from 'node:fs';
    import { syncBuiltinESMExports } from 'node:module';
    cp.spawnSync = (command, args) => {
      writeFileSync(${JSON.stringify(calls)}, JSON.stringify({ command, args }));
      return { status: 0, stdout: ${JSON.stringify(version + '\n')}, stderr: '' };
    };
    syncBuiltinESMExports();
  `)
  const result = spawnSync(process.execPath, ['--import', pathToFileURL(preload).href,
    'scripts/release/check-npm-trusted-publishing.mjs'], {
    cwd: root, encoding: 'utf8', timeout: 30_000,
  })
  assert.ifError(result.error)
  assert.equal(JSON.parse(readFileSync(calls, 'utf8')).args.at(-1), '--version')
  return result
}

for (const [version, status] of [['11.5.1', 0], ['11.5.0', 1]]) {
  test(`the trusted-publishing CLI checks npm ${version} without authenticating`, t => {
    const result = trustedPublishingCli(t, version)
    assert.equal(result.status, status, result.stderr)
    if (status === 0) {
      assert.equal(result.stdout.trim(), 'npm 11.5.1 supports trusted publishing')
      assert.equal(result.stderr, '')
    } else {
      assert.equal(result.stdout, '')
      assert.match(result.stderr, /npm 11\.5\.0 does not support trusted publishing; release requires npm >= 11\.5\.1/)
    }
  })
}
