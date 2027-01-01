// The release and CI workflows are configuration, so nothing type-checks them and nothing runs
// them until a dispatch. These assertions pin the properties whose violation is silent and
// expensive: publishing out of order, publishing with a long-lived token, or shipping a gate that
// no workflow invokes.
import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import test from 'node:test'
import { readFile } from 'node:fs/promises'

import { parseDocument } from 'yaml'


const ci = await readFile(new URL('../../.github/workflows/ci.yml', import.meta.url), 'utf8')
const audit = await readFile(new URL('../../.github/workflows/audit.yml', import.meta.url), 'utf8')
const rootManifest = JSON.parse(await readFile(new URL('../../package.json', import.meta.url), 'utf8'))

test('CI runs the npm suite, the version gate, and the install simulation', () => {
  assert.match(ci, /run: npm test/)
  assert.match(ci, /run: npm run check:versions/)
  assert.match(ci, /run: npm run pack:check/)
  assert.match(ci, /install-simulation\.test\.mjs/)
  // The simulation must be unable to degrade into a skip on the job that exists to run it.
  assert.match(ci, /VITEST_DEDUP_REQUIRE_INSTALL_SIM: "1"/)
  // Windows exercises the `.exe` binary name and npm's .cmd bin shim.
  assert.match(ci, /os: \[ubuntu-22\.04, windows-latest\]/)
})

test('the JavaScript coverage job provisions gitleaks before running scanner tests', () => {
  const start = ci.indexOf('\n  quality-gates:')
  const end = ci.indexOf('\n  memory:', start)
  const job = ci.slice(start, end)
  assert.ok(start > -1 && end > start, 'ci.yml has no bounded quality-gates job')
  const install = job.indexOf('name: Install gitleaks')
  const coverage = job.indexOf('npm run check:coverage:js')
  assert.ok(install > -1, 'the coverage suite exercises the secret scanner but installs no gitleaks')
  assert.ok(install < coverage, 'gitleaks must be available before the coverage suite starts')
  const setup = job.slice(install, coverage)
  assert.match(setup, /GITLEAKS_VERSION: \d+\.\d+\.\d+/)
  assert.match(setup, /GITLEAKS_SHA256: [a-f0-9]{64}/)
  assert.match(job, /runs-on: macos-15\n/)
  assert.match(setup, /_darwin_arm64\.tar\.gz/)
  assert.match(setup, /shasum -a 256 --check/)
  assert.match(setup, /GITHUB_PATH/)
})

test('both history scans use the pinned gitleaks with the repository config', () => {
  const scans = [
    ['ci.yml', ci.slice(ci.indexOf('\n  secret-history:'), ci.indexOf('\n  rust-msrv:'))],
    ['audit.yml', audit.slice(audit.indexOf('\n  secret-history:'))],
  ]
  for (const [name, job] of scans) {
    assert.ok(job.length > 0, `${name} has no secret-history job`)
    assert.match(job, /GITLEAKS_VERSION: \d+\.\d+\.\d+/, `${name}: unpinned gitleaks`)
    assert.match(job, /GITLEAKS_SHA256: [a-f0-9]{64}/, `${name}: unverified gitleaks`)
    assert.match(job, /sha256sum --check --strict/, `${name}: checksum not enforced`)
    assert.match(job, /gitleaks git --config \.gitleaks\.toml /, `${name}: scan ignores the allowlist config`)
    assert.doesNotMatch(job, /gitleaks-action/, `${name}: bundled gitleaks engine`)
  }
  const version = (job) => /GITLEAKS_VERSION: (\S+)/.exec(job)[1]
  assert.equal(version(scans[0][1]), version(scans[1][1]), 'the two scans must run the same gitleaks version')
})

test('every npm script CI invokes exists in package.json', () => {
  const invoked = [...ci.matchAll(/run: npm run ([a-z:-]+)/g)].map((match) => match[1])
  assert.ok(invoked.length >= 2, `found ${invoked.length} npm script invocations in ci.yml`)
  for (const name of invoked) {
    assert.ok(rootManifest.scripts[name], `ci.yml runs "npm run ${name}", which is not defined`)
  }
})

const ciDocument = parseDocument(ci).toJS()

test('the promised minimum Node runtime exercises the real launcher on both shim platforms', () => {
  const job = ciDocument.jobs['launcher-compatibility']
  assert.deepEqual(job.strategy.matrix.os, ['ubuntu-22.04', 'windows-latest'])
  assert.equal(job.steps.find(step => step.uses?.startsWith('actions/setup-node@')).with['node-version'], 20)
  assert.ok(job.steps.some(step => step.run === 'node --test npm/test/launcher.test.mjs'))
  assert.ok(!job.steps.some(step => step.run?.includes('npm ci')), 'the public launcher needs no development dependencies')
})

test('CI measures Rust coverage on PRs and only uploads it on trusted events', () => {
  const coverage = ciDocument.jobs['rust-coverage']
  assert.equal(coverage.if, undefined)
  const measure = coverage.steps.find(step => step.run === 'npm run check:coverage:rust')
  assert.ok(measure)
  assert.equal(measure.if, undefined)
  assert.match(rootManifest.scripts['check:not-run'], /check:coverage:rust[^']*CI runs it on pull requests and pushes to main\./)
  const reports = coverage.steps.filter(step => ['Export Rust coverage as lcov', 'Upload Rust coverage to Codecov'].includes(step.name))
  assert.equal(reports.length, 2)
  for (const step of reports) assert.equal(step.if, "github.event_name != 'pull_request'")
})

test('the required CI result depends on every job and rejects missing or unsuccessful results', () => {
  const { 'required-ci': required, ...jobs } = ciDocument.jobs
  assert.ok(required, 'CI must expose one stable required job')
  assert.equal(required.name, 'CI required')
  assert.equal(required.if, '${{ always() }}')
  assert.deepEqual([...required.needs].sort(), Object.keys(jobs).sort())
  const [step] = required.steps
  assert.equal(step.shell, 'bash')
  const invocation = /^node -e '([\s\S]*)'\s*$/.exec(step.run)
  assert.ok(invocation, 'the gate passes one literal script to Node without interpolating runner values')
  assert.equal(step.env.JOB_RESULTS, '${{ toJSON(needs) }}')
  assert.equal(Number(step.env.EXPECTED_JOB_COUNT), required.needs.length)
  const passed = Object.fromEntries(Object.keys(jobs).map(name => [name, { result: 'success' }]))
  const { 'rust-coverage': _coverage, ...missingCoverage } = passed
  const scenarios = [
    [passed, true],
    [{}, false],
    [missingCoverage, false],
    ...['failure', 'skipped', 'cancelled', 'unknown', undefined].map(result => [{ ...passed, 'rust-coverage': { result } }, false]),
  ]
  for (const [results, pass] of scenarios) {
    const env = { ...process.env, ...step.env, JOB_RESULTS: JSON.stringify(results) }
    const check = spawnSync(process.execPath, ['-e', invocation[1]], { env, encoding: 'utf8' })
    assert.ifError(check.error)
    assert.equal(check.status, pass ? 0 : 1, check.stderr)
  }
})

test('only pull request runs cancel each other', () => {
  const { group, 'cancel-in-progress': cancel } = ciDocument.concurrency
  assert.equal(group, "ci-${{ github.event_name == 'pull_request' && github.ref || github.run_id }}")
  assert.equal(cancel, "${{ github.event_name == 'pull_request' }}")
})

test('every job that builds the release binary shares one cache', () => {
  const builders = Object.entries(ciDocument.jobs).filter(([, job]) =>
    job.steps.some((step) => /cargo build --release/.test(step.run ?? '')))
  assert.ok(builders.length >= 6, `found ${builders.length} release-building jobs`)
  for (const [name, job] of builders) {
    const cache = job.steps.find((step) => step.uses?.startsWith('Swatinem/rust-cache@'))
    assert.equal(cache?.with?.['shared-key'], 'release', `${name} does not use the shared release cache`)
  }
})

test('the attribution sweep runs in CI', () => {
  assert.ok(ciDocument.jobs['docs-accuracy'].steps.some((step) => step.run === 'npm run check:names'))
})

test('the hosted Action job pins a release no older than 0.5.1 and not yet unpublished', () => {
  const step = ciDocument.jobs['action-hosted'].steps.find((s) => s.uses === './')
  const parse = (v) => v.split('-')[0].split('.').map(Number)
  const order = (x, y) => x.reduce((d, n, i) => d || n - y[i], 0)
  assert.match(step.with.version, /^\d+\.\d+\.\d+$/)
  assert.ok(order(parse(step.with.version), [0, 5, 1]) >= 0, `pinned ${step.with.version}`)
  assert.ok(order(parse(step.with.version), parse(rootManifest.version)) <= 0, `pinned ${step.with.version} is newer than ${rootManifest.version}`)
})
