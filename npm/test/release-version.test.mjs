import assert from 'node:assert/strict'
import { cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import test from 'node:test'
import { checkVersions } from '../../scripts/release/check-release-version.mjs'
import { BUMPED_FILES } from '../../scripts/release/bump-version.mjs'
import { TARGETS } from '../lib/targets.mjs'

/** Keep a complete valid release tree as the positive control for every one-site mutation. */
function fixture(t) {
  const root = mkdtempSync(join(tmpdir(), 'release-versions-'))
  t.after(() => rmSync(root, { recursive: true, force: true }))
  for (const path of BUMPED_FILES) {
    mkdirSync(dirname(join(root, path)), { recursive: true })
    cpSync(new URL(`../../${path}`, import.meta.url), join(root, path))
  }
  const result = checkVersions({ root, env: {} })
  assert.ok(result.checks >= 52)
  return { root, version: result.version }
}

/** Change exactly one JSON input and keep all other release sites valid. */
function changeJson(root, path, change) {
  const file = join(root, path)
  const value = JSON.parse(readFileSync(file, 'utf8'))
  change(value)
  writeFileSync(file, JSON.stringify(value))
}

const FIRST = Object.values(TARGETS)[0]
const WORKSPACE = `npm/platforms/${FIRST.packageDirectory}`
const LINK = `node_modules/${FIRST.packageName}`
const CASES = [
  ['package.json', value => { value.version = '999.0.0' }, /package.json version differs/],
  ['package.json', value => { value.workspaces = [] }, /platform workspaces must be local links/],
  ['package.json', value => { delete value.optionalDependencies[FIRST.packageName] }, /optionalDependencies do not match/],
  ['package.json', value => { value.optionalDependencies[FIRST.packageName] = '999.0.0' }, /is pinned to/],
  ['package.json', value => { value.bin = {} }, /bin does not point/],
  ['package.json', value => { value.files = [] }, /files allowlist omits/],
  ['package-lock.json', value => { value.version = '999.0.0' }, /package-lock.json version differs/],
  ['package-lock.json', value => { value.packages[''].version = '999.0.0' }, /root version differs/],
  ['package-lock.json', value => { value.packages[''].optionalDependencies = {} }, /optional pins differ/],
  ['package-lock.json', value => { value.packages[''].workspaces = [] }, /workspace declaration differs/],
  ['package-lock.json', value => { delete value.packages[WORKSPACE] }, /workspace entries differ/],
  ['package-lock.json', value => { delete value.packages[LINK] }, /platform links differ/],
  ['package-lock.json', value => { value.packages[WORKSPACE].version = '999.0.0' }, /lock entry differs/],
  ['package-lock.json', value => { value.packages[LINK].link = false }, /not a local lock link/],
  [`${WORKSPACE}/package.json`, value => { value.version = '999.0.0' }, /differs from the target definition/],
]

for (const [path, mutation, message] of CASES) {
  test(`version gate rejects ${path}: ${message}`, t => {
    const { root } = fixture(t)
    changeJson(root, path, mutation)
    assert.throws(() => checkVersions({ root, env: {} }), message)
  })
}

test('version gate rejects drift in Cargo, release workflow and README sites', t => {
  const { root, version } = fixture(t)
  for (const [path, message] of [
    ['Cargo.lock', /Cargo.lock disagrees/],
    ['.github/workflows/release.yml', /Release workflow default differs/],
    ['README.md', /README.md pins/],
  ]) {
    const file = join(root, path)
    const original = readFileSync(file, 'utf8')
    assert.ok(original.includes(version), path)
    writeFileSync(file, original.replaceAll(version, '999.0.0'))
    assert.throws(() => checkVersions({ root, env: {} }), message)
    writeFileSync(file, original)
  }
  writeFileSync(join(root, 'README.md'), 'No release pins.\n')
  assert.throws(() => checkVersions({ root, env: {} }), /no Action version pin/)
})

test('version gate validates release environment and the complete platform directory set', t => {
  const { root, version } = fixture(t)
  assert.ok(checkVersions({ root, env: { EXPECTED_VERSION: version, RELEASE_TAG: `v${version}` } }).checks >= 54)
  assert.throws(() => checkVersions({ root, env: { EXPECTED_VERSION: '999.0.0' } }), /but the release is/)
  assert.throws(() => checkVersions({ root, env: { RELEASE_TAG: 'main' } }), /does not name version/)
  mkdirSync(join(root, 'npm/platforms/unexpected'))
  assert.throws(() => checkVersions({ root, env: {} }), /workspace directories differ/)
})
