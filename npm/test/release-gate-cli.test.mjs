import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'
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

test('the trusted-publishing CLI verifies the actual installed npm without authenticating', () => {
  const result = spawnSync(process.execPath, ['scripts/release/check-npm-trusted-publishing.mjs'], {
    cwd: root, encoding: 'utf8', timeout: 30_000,
  })
  assert.ifError(result.error)
  assert.equal(result.status, 0, result.stderr)
  assert.match(result.stdout, /npm.*trusted publishing/i)
})
