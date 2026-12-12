// The release and CI workflows are configuration, so nothing type-checks them and nothing runs
// them until a dispatch. These assertions pin the properties whose violation is silent and
// expensive: publishing out of order, publishing with a long-lived token, or shipping a gate that
// no workflow invokes.
import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import test from 'node:test'
import { readFile } from 'node:fs/promises'

import { parseDocument } from 'yaml'

import { TARGETS } from '../lib/targets.mjs'

const release = await readFile(new URL('../../.github/workflows/release.yml', import.meta.url), 'utf8')
const ci = await readFile(new URL('../../.github/workflows/ci.yml', import.meta.url), 'utf8')
const audit = await readFile(new URL('../../.github/workflows/audit.yml', import.meta.url), 'utf8')
const rootManifest = JSON.parse(await readFile(new URL('../../package.json', import.meta.url), 'utf8'))

test('release publication is manual and all jobs check out the event commit', () => {
  const trigger = release.slice(release.indexOf('\non:'), release.indexOf('\npermissions:'))
  assert.match(trigger, /workflow_dispatch:/)
  assert.doesNotMatch(trigger, /\n  push:/)
  assert.equal((release.match(/- uses: actions\/checkout@[a-f0-9]{40}/g) ?? []).length, 7)
  assert.equal((release.match(/ref: \$\{\{ github\.sha \}\}/g) ?? []).length, 7)
  assert.equal((release.match(/persist-credentials: false/g) ?? []).length, 7)
  const resolve = release.slice(release.indexOf('\n  resolve:'), release.indexOf('\n  build:'))
  assert.match(resolve, /fetch-depth: 0/)
  assert.match(resolve, /node scripts\/release\/validate-release-context\.mjs/)
  assert.ok(resolve.indexOf('validate-release-context.mjs --remote') > -1 &&
    resolve.indexOf('validate-release-context.mjs --remote') < resolve.indexOf('check-recovery-release.mjs'),
    'the live tag and main ancestry must be checked before npm-only recovery')
  assert.match(resolve, /tag_sha=\$\(git rev-parse --verify "refs\/tags\/v\$\{RELEASE_VERSION\}\^\{commit\}"\)/)
})

/** The text of one job of release.yml, up to the next job. */
function job(name) {
  const start = release.indexOf(`\n  ${name}:\n`)
  assert.ok(start > -1, `release.yml has no ${name} job`)
  const next = release.slice(start + 1).search(/\n  [a-z-]+:\n/)
  return next === -1 ? release.slice(start) : release.slice(start, start + 1 + next)
}

test('the corpus comparison runs before both rehearsal and publication, and never in npm-only recovery', () => {
  const compare = job('compare')
  assert.match(compare, /needs: \[resolve, build\]/)
  assert.match(compare, /if: inputs\.publish_npm_only != true/)
  assert.match(compare, /fetch-depth: 0/, 'the previous tag must be reachable')
  assert.match(compare, /name: binary-x86_64-unknown-linux-gnu/)
  assert.match(compare, /release-comparison\.mjs compare/)
  assert.match(compare, /name: corpus-comparison/)
  assert.match(compare, /contents: read/)
  assert.doesNotMatch(compare, /contents: write|id-token/, 'comparing needs no write access')
  assert.match(job('rehearse'), /needs: \[resolve, build, compare\]/)
  assert.match(job('publish'), /needs: \[resolve, build, compare\]/)
  for (const name of ['publish-crate', 'publish-npm']) {
    assert.doesNotMatch(job(name), /needs:[^\n]*compare/, `${name} must not wait for a comparison`)
  }
})

test('rehearsal shows the comparison section and publication writes it into the notes exactly once', () => {
  const rehearse = job('rehearse')
  assert.match(rehearse, /name: corpus-comparison/)
  assert.match(rehearse, /test -s release-comparison\/notes-section\.md/, 'a missing section fails the rehearsal')
  const publish = job('publish')
  const create = publish.indexOf('softprops/action-gh-release')
  const add = publish.indexOf('release-comparison.mjs apply')
  assert.ok(create > -1 && add > create, 'the section is added after the release and its notes exist')
  assert.match(publish, /name: corpus-comparison/)
  assert.doesNotMatch(publish.slice(create, add), /body(_path)?:/, 'the release step does not also carry the section')
  assert.match(publish, /--section release-comparison\/notes-section\.md/)
  // Nothing follows the notes step in the job, so its failure fails the job and holds the jobs that need it.
  const steps = [...publish.matchAll(/^      - (?:name|uses|id): ([^\n]+)/gm)].map((match) => match[1])
  assert.equal(steps.at(-1), 'Add the corpus comparison to the release notes', 'the notes step is the last step of publish')
  assert.match(job('publish-npm'), /needs: \[resolve, build, publish\]/)
  assert.match(release, /generate_release_notes: true/)
})

test('the comparison artifact is not picked up by the release-asset globs', () => {
  assert.doesNotMatch(release, /name: release-comparison/)
  assert.doesNotMatch(release, /pattern: corpus-/)
})

test('npm publishing runs only after the GitHub release exists', () => {
  const job = release.slice(release.indexOf('\n  publish-npm:'))
  assert.ok(job.length > 0, 'release.yml has no publish-npm job')
  assert.match(job, /needs: \[resolve, build, publish\]/)
  assert.match(job, /!cancelled\(\)/)
  // A single script owns the platform-first ordering; the workflow must not reimplement it as a
  // sequence of steps that a later edit could reorder.
  assert.match(job, /node scripts\/release\/publish-npm-packages\.mjs/)
  assert.doesNotMatch(job, /npm publish/)
})

test('npm-only recovery verifies the existing release and skips release and crate creation', () => {
  assert.match(release, /publish_npm_only:\s*\n\s*description:[^\n]+\n\s*type: boolean\s*\n\s*default: false/)
  const resolve = release.slice(release.indexOf('\n  resolve:'), release.indexOf('\n  build:'))
  const publish = release.slice(release.indexOf('\n  publish:'), release.indexOf('\n  publish-crate:'))
  const crate = release.slice(release.indexOf('\n  publish-crate:'), release.indexOf('\n  publish-npm:'))
  const npm = release.slice(release.indexOf('\n  publish-npm:'))
  assert.match(resolve, /check-recovery-release\.mjs/)
  assert.match(publish, /!inputs\.publish_npm_only/)
  assert.match(crate, /!inputs\.publish_npm_only/)
  assert.match(npm, /recover-npm-binaries\.mjs native/)
  assert.match(npm, /verify-npm-binaries\.mjs/)
})

test('crate publishing uses the exact release commit and crates.io OIDC after the GitHub release', () => {
  const start = release.indexOf('\n  publish-crate:')
  const end = release.indexOf('\n  publish-npm:', start)
  assert.ok(start > -1 && end > start, 'release.yml has no bounded crate publication job')
  const job = release.slice(start, end)
  assert.match(job, /needs: \[resolve, build, publish\]/)
  assert.match(job, /inputs\.publish == true/)
  assert.match(job, /vars\.PUBLISH_CRATES == 'true'/)
  assert.match(job, /environment: crates-io/)
  assert.match(job, /permissions:\s*\n\s*contents: read\s*\n\s*id-token: write/)
  assert.match(job, /rust-lang\/crates-io-auth-action@/)
  assert.match(job, /CARGO_REGISTRY_TOKEN: \$\{\{ steps\.crates-io-auth\.outputs\.token \}\}/)
  assert.match(job, /cargo publish --locked/)
  assert.doesNotMatch(job, /secrets\.|cargo login/)
})

test('publication checks the live tag immediately before release creation and pins its target', () => {
  const publish = release.slice(release.indexOf('\n  publish:'), release.indexOf('\n  publish-crate:'))
  const finalCheck = publish.indexOf('validate-release-context.mjs --remote')
  const releaseAction = publish.indexOf('softprops/action-gh-release@')
  assert.ok(finalCheck > -1 && releaseAction > finalCheck)
  assert.match(publish, /fetch-depth: 0/)
  assert.match(publish, /target_commitish: \$\{\{ github\.sha \}\}/)
  assert.match(publish.slice(publish.indexOf('Revalidate live tag'), releaseAction), /EVENT_SHA: \$\{\{ github\.sha \}\}/)
})

test('GitHub release publishes signed archives, checksums, and provenance bundle', () => {
  const publish = release.slice(release.indexOf('\n  publish:'), release.indexOf('\n  publish-crate:'))
  const sign = publish.indexOf('cosign sign-blob --yes --bundle')
  const attest = publish.indexOf('actions/attest-build-provenance@')
  const releaseAction = publish.indexOf('softprops/action-gh-release@')
  assert.match(publish, /environment: github-release/)
  assert.ok(sign > -1 && attest > sign && releaseAction > attest,
    'signing and attestation must precede release creation')
  assert.match(publish, /dist\/\*\.tar\.gz dist\/\*\.sha256/)
  assert.match(publish, /dist\/vitest-dedup\.intoto\.jsonl/)
  assert.match(publish.slice(releaseAction), /dist\/\*\.sigstore\.json/)
})

test('publication is gated by the exact release tag, not owner identity', () => {
  const publishStart = release.indexOf('\n  publish:')
  const crateStart = release.indexOf('\n  publish-crate:')
  const npmStart = release.indexOf('\n  publish-npm:')
  assert.ok(publishStart > -1 && crateStart > publishStart && npmStart > crateStart,
    'release.yml has no bounded publish jobs')

  const githubReleaseJob = release.slice(publishStart, crateStart)
  const crateReleaseJob = release.slice(crateStart, npmStart)
  const npmReleaseJob = release.slice(npmStart)
  assert.doesNotMatch(release, /github\.(?:triggering_actor|actor) == github\.repository_owner/)
  assert.match(githubReleaseJob, /if: inputs\.publish == true/)
  assert.match(crateReleaseJob, /inputs\.publish == true/)
  assert.match(npmReleaseJob, /inputs\.publish == true/)
  assert.match(npmReleaseJob, /vars\.PUBLISH_NPM == 'true'/)
})

test('manual dispatch rehearses by default and publishing requires an explicit choice', () => {
  assert.match(release, /workflow_dispatch:\s*\n\s*inputs:[\s\S]*?publish:\s*\n\s*description:[^\n]+\n\s*type: boolean\s*\n\s*default: false/)

  const rehearseStart = release.indexOf('\n  rehearse:')
  const publishStart = release.indexOf('\n  publish:')
  const npmStart = release.indexOf('\n  publish-npm:')
  assert.ok(rehearseStart > -1 && publishStart > rehearseStart && npmStart > publishStart)
  const rehearse = release.slice(rehearseStart, publishStart)
  const publish = release.slice(publishStart, release.indexOf('\n  publish-crate:'))
  assert.match(rehearse, /if: inputs\.publish != true/)
  assert.match(rehearse, /needs: \[resolve, build, compare\]/)
  assert.match(rehearse, /verify-npm-binaries\.mjs/)
  assert.match(rehearse, /install-simulation\.test\.mjs/)
  assert.match(rehearse, /prepare-npm-packages\.mjs native/)
  assert.match(rehearse, /npm pack/)
  assert.match(rehearse, /actions\/upload-artifact@/)
  assert.doesNotMatch(rehearse, /action-gh-release|npm publish|publish-npm-packages\.mjs/)
  assert.match(publish, /if: inputs\.publish == true/)
  assert.match(release, /permissions:\s*\n\s*contents: read/)
  assert.match(publish, /permissions:\s*\n\s*contents: write\s*\n\s*id-token: write\s*\n\s*attestations: write/)
})

test('release builds install each target for the repository toolchain', () => {
  const start = release.indexOf('\n  build:')
  const end = release.indexOf('\n  rehearse:', start)
  assert.ok(start > -1 && end > start, 'release.yml has no bounded build job')
  const build = release.slice(start, end)
  const install = build.indexOf('rustup target add "$RUST_TARGET"')
  const compile = build.indexOf('cargo build --release --locked --target "$RUST_TARGET"')
  assert.ok(install > -1 && compile > install, 'target must be installed for the active toolchain before compilation')
})

test('npm publishing authenticates with OIDC and never a stored token', () => {
  const job = release.slice(release.indexOf('\n  publish-npm:'))
  assert.match(job, /permissions:\s*\n\s*contents: read\s*\n\s*id-token: write/)
  assert.match(job, /check-npm-trusted-publishing\.mjs/)
  // Matched against usage, not prose: the job's own comment explains why no token exists, and a
  // check that tripped over the explanation would have to be deleted rather than satisfied.
  assert.doesNotMatch(release, /NODE_AUTH_TOKEN:/)
  // Registry credentials stay OIDC-only. The one stored secret is the website dispatch token, a
  // cross-repository call that cannot use OIDC; any other secret reference fails.
  const secretNames = [...release.matchAll(/\$\{\{\s*secrets\.([A-Za-z0-9_]+)/g)].map((match) => match[1])
  assert.deepEqual(secretNames.filter((name) => name !== 'SITE_DISPATCH_TOKEN'), [])
})

test('the npm binaries are tied to the attested release archives before publishing', () => {
  const job = release.slice(release.indexOf('\n  publish-npm:'))
  assert.match(job, /pattern: binary-\*/)
  assert.match(job, /pattern: release-\*/)
  assert.match(job, /verify-npm-binaries\.mjs/)
  // Both artifact kinds have to be produced by the build job, or the publish job downloads nothing.
  assert.match(release, /name: binary-\$\{\{ matrix\.rustTarget \}\}/)
  assert.match(release, /name: release-\$\{\{ matrix\.key \}\}/)
})

test('platform packages use checked-in workspaces and gain binaries at release time', () => {
  assert.match(release, /prepare-npm-packages\.mjs native/)
  assert.deepEqual(rootManifest.workspaces, ['npm/platforms/*'])
  assert.match(ci, /npm ci --force --no-audit --no-fund/)
})

test('the version gate runs before anything is published', () => {
  const job = release.slice(release.indexOf('\n  publish-npm:'))
  const gate = job.indexOf('check-release-version.mjs')
  const publish = job.indexOf('publish-npm-packages.mjs')
  assert.ok(gate > -1 && publish > -1 && gate < publish, 'versions must be checked before publish')
})

test('every optional dependency corresponds to a target the release actually builds', () => {
  assert.deepEqual(
    Object.keys(rootManifest.optionalDependencies).sort(),
    Object.values(TARGETS).map((target) => target.packageName).sort(),
  )
})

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
  assert.equal(step.shell, 'node {0}')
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
    const check = spawnSync(process.execPath, ['-e', step.run], { env, encoding: 'utf8' })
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
  const parse = (v) => v.split('.').map(Number)
  const order = (x, y) => x.reduce((d, n, i) => d || n - y[i], 0)
  assert.match(step.with.version, /^\d+\.\d+\.\d+$/)
  assert.ok(order(parse(step.with.version), [0, 5, 1]) >= 0, `pinned ${step.with.version}`)
  assert.ok(order(parse(step.with.version), parse(rootManifest.version)) <= 0, `pinned ${step.with.version} is newer than ${rootManifest.version}`)
})

/** Evaluate the workflow's boolean-only job conditions against explicit dependency results. */
function releaseCondition(expression, { recovery = false, publish = true, enabled = true, cancelled = false, resolve = 'success', build = 'success', release = 'success' } = {}) {
  const js = expression.replace(/^\s*\$\{\{|\}\}\s*$/g, '')
    .replaceAll('cancelled()', JSON.stringify(cancelled))
    .replaceAll('inputs.publish_npm_only', JSON.stringify(recovery))
    .replaceAll('inputs.publish', JSON.stringify(publish))
    .replaceAll('vars.PUBLISH_NPM', JSON.stringify(enabled ? 'true' : 'false'))
    .replaceAll('needs.resolve.result', JSON.stringify(resolve))
    .replaceAll('needs.build.result', JSON.stringify(build))
    .replaceAll('needs.publish.result', JSON.stringify(release))
  assert.match(js, /^[\s()!&|='"a-z]+$/, 'only the modeled boolean expression may execute')
  return Function(`return (${js})`)()
}

test('npm recovery skips builds and consumes authenticated archives while normal publication stays gated', () => {
  const workflow = parseDocument(release).toJS()
  const jobs = workflow.jobs
  assert.equal(releaseCondition(jobs.build.if, { recovery: true }), false)
  assert.equal(releaseCondition(jobs.build.if), true)
  assert.equal(releaseCondition(jobs.build.if, { publish: false }), true)
  const condition = jobs['publish-npm'].if
  assert.equal(releaseCondition(condition, { recovery: true, build: 'skipped', release: 'skipped' }), true)
  assert.equal(releaseCondition(condition), true)
  for (const state of [
    { build: 'failure' }, { build: 'skipped' }, { release: 'failure' }, { release: 'skipped' },
    { recovery: true, build: 'failure', release: 'skipped' },
    { recovery: true, build: 'skipped', release: 'failure' },
    ...['failure', 'cancelled', 'skipped'].map(resolve => ({ recovery: true, build: 'skipped', release: 'skipped', resolve })),
    { recovery: true, build: 'skipped', release: 'skipped', cancelled: true },
    { recovery: true, build: 'skipped', release: 'skipped', publish: false },
    { recovery: true, build: 'skipped', release: 'skipped', enabled: false },
  ]) assert.equal(releaseCondition(condition, state), false, JSON.stringify(state))
  const steps = jobs['publish-npm'].steps
  const recovery = steps.findIndex(step => step.run?.includes('recover-npm-binaries.mjs'))
  const prepare = steps.findIndex(step => step.run?.includes('prepare-npm-packages.mjs'))
  const live = steps.findIndex(step => step.run?.includes('validate-release-context.mjs --remote'))
  assert.ok(recovery > -1 && recovery < live && live < prepare)
  assert.equal(steps[recovery].if, 'inputs.publish_npm_only')
  assert.equal(steps[recovery].env.RELEASE_SHA, '${{ github.sha }}')
  assert.equal(steps[recovery].env.GH_REPO, '${{ github.repository }}')
  assert.equal(jobs['publish-npm'].env.VERSION, '${{ needs.resolve.outputs.version }}')
  const downloads = steps.filter(step => step.uses?.startsWith('actions/download-artifact@'))
  assert.equal(downloads.length, 2)
  for (const step of downloads) assert.equal(step.if, '!inputs.publish_npm_only')
  assert.equal(steps.find(step => step.run?.includes('verify-npm-binaries.mjs')).if, '!inputs.publish_npm_only')
})
