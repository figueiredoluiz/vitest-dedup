#!/usr/bin/env node
// Asserts every version site in the repository agrees with Cargo.toml.
//
// Cargo.toml is the source of truth because `.github/workflows/release.yml` already refuses to
// build a tag that disagrees with it. This gate extends that one comparison to the rest of the
// tree: the npm launcher's version and its eight `optionalDependencies`, the lockfile, the
// and the documented Action pins. Every one of those can drift independently, and
// each drift ships a different wrong thing -- a launcher that resolves platform packages nobody
// published, a README telling users to pin a version that does not exist, a release with no notes.
//
// Optional environment, used by the release workflow:
//   EXPECTED_VERSION  the version being released; must equal Cargo.toml's.
//   RELEASE_TAG       the tag being released; must be `v<version>`.
import assert from 'node:assert/strict'
import { readFileSync, readdirSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

import { TARGETS } from '../../npm/lib/targets.mjs'
import { platformManifest } from './platform-package.mjs'
import { cargoLockVersion, cargoVersion, readmeVersionSites, releaseWorkflowVersion } from './version-sites.mjs'
import { runAsGate } from '../check/lib/gate-main.mjs'

const repoRoot = resolve(dirname(fileURLToPath(import.meta.url)), '..', '..')

/** Validate one release tree using the same comparisons as the command-line gate. */
export function checkVersions({ root = repoRoot, env = process.env } = {}) {
  const read = (relative) => readFileSync(join(root, relative), 'utf8')

  const version = cargoVersion(read('Cargo.toml'))
  let checks = 0
  const checked = (message, assertion) => {
    checks += 1
    assertion(message)
  }

  checked('Cargo.lock disagrees with Cargo.toml', (message) =>
    assert.equal(cargoLockVersion(read('Cargo.lock')), version, message))
  checked('Release workflow default differs from Cargo.toml', (message) =>
    assert.equal(releaseWorkflowVersion(read('.github/workflows/release.yml')), version, message))

  const manifest = JSON.parse(read('package.json'))
  checked('package.json version differs from Cargo.toml', (message) =>
    assert.equal(manifest.version, version, message))
  checked('platform workspaces must be local links', (message) =>
    assert.deepEqual(manifest.workspaces, ['npm/platforms/*'], message))

  // The launcher's optional dependencies ARE the platform matrix. A name here that no release job
  // builds is a package that will never exist; a target with no entry here is a platform the
  // launcher can resolve a package name for but npm will never install.
  checked('package.json optionalDependencies do not match npm/prebuilt-targets.json', (message) =>
    assert.deepEqual(
      Object.keys(manifest.optionalDependencies).sort(),
      Object.values(TARGETS).map((target) => target.packageName).sort(),
      message,
    ))
  for (const [name, declared] of Object.entries(manifest.optionalDependencies)) {
    checked(`${name} is pinned to ${declared}, not ${version}`, (message) =>
      assert.equal(declared, version, message))
  }

  const lock = JSON.parse(read('package-lock.json'))
  checked('package-lock.json version differs from Cargo.toml', (message) =>
    assert.equal(lock.version, version, message))
  checked('package-lock.json root version differs from Cargo.toml', (message) =>
    assert.equal(lock.packages?.['']?.version, version, message))
  checked('package-lock.json optional pins differ from package.json', (message) =>
    assert.deepEqual(lock.packages?.['']?.optionalDependencies, manifest.optionalDependencies, message))
  checked('package-lock.json workspace declaration differs from package.json', (message) =>
    assert.deepEqual(lock.packages?.['']?.workspaces, manifest.workspaces, message))

  const targets = Object.values(TARGETS)
  const expectedDirectories = targets.map((target) => target.packageDirectory).sort()
  checked('platform workspace directories differ from release targets', (message) =>
    assert.deepEqual(
      readdirSync(join(root, 'npm', 'platforms'), { withFileTypes: true })
        .filter((entry) => entry.isDirectory()).map((entry) => entry.name).sort(),
      expectedDirectories,
      message,
    ))
  const workspaceEntries = Object.keys(lock.packages).filter((path) => path.startsWith('npm/platforms/'))
  const workspaceLinks = Object.keys(lock.packages).filter((path) => path.startsWith('node_modules/vitest-dedup-'))
  checked('package-lock.json workspace entries differ from release targets', (message) =>
    assert.deepEqual(workspaceEntries.sort(), expectedDirectories.map((dir) => `npm/platforms/${dir}`).sort(), message))
  checked('package-lock.json platform links differ from release targets', (message) =>
    assert.deepEqual(workspaceLinks.sort(), targets.map((target) => `node_modules/${target.packageName}`).sort(), message))
  for (const target of targets) {
    const directory = `npm/platforms/${target.packageDirectory}`
    const expected = platformManifest(target, version)
    checked(`${directory}/package.json differs from the target definition`, (message) =>
      assert.deepEqual(JSON.parse(read(`${directory}/package.json`)), expected, message))
    checked(`${directory} lock entry differs from the manifest`, (message) =>
      assert.deepEqual(lock.packages[directory], {
        name: expected.name, version, cpu: expected.cpu, ...(expected.libc && { libc: expected.libc }),
        license: expected.license, os: expected.os,
      }, message))
    checked(`${directory} is not a local lock link`, (message) =>
      assert.deepEqual(lock.packages[`node_modules/${expected.name}`], { resolved: directory, link: true }, message))
  }

  checked('package.json bin does not point at the launcher', (message) =>
    assert.deepEqual(manifest.bin, { 'vitest-dedup': 'npm/bin/vitest-dedup.js' }, message))
  for (const entry of ['npm/bin/', 'npm/lib/', 'npm/prebuilt-targets.json']) {
    checked(`package.json files allowlist omits ${entry}, so the published package cannot run`, (m) =>
      assert.ok(manifest.files.includes(entry), m))
  }

  const readme = readmeVersionSites(read('README.md'))
  checked('README.md carries no Action version pin; the pattern that finds them has drifted', (m) =>
    assert.ok(readme.versions.length > 0, m))
  for (const pinned of readme.versions) {
    checked(`README.md pins version ${pinned}, not ${version}`, (message) =>
      assert.equal(pinned, version, message))
  }
  checked('README.md carries no exact Action tag; the pattern that finds it has drifted', (m) =>
    assert.ok(readme.actionTags.length > 0, m))
  for (const pinned of readme.actionTags) {
    checked(`README.md pins the Action at @v${pinned}, not @v${version}`, (message) =>
      assert.equal(pinned, version, message))
  }


  if (env.EXPECTED_VERSION) {
    checked(`Cargo.toml is ${version} but the release is ${env.EXPECTED_VERSION}`, (m) =>
      assert.equal(version, env.EXPECTED_VERSION, m))
  }
  if (env.RELEASE_TAG) {
    checked(`release tag ${env.RELEASE_TAG} does not name version ${version}`, (m) =>
      assert.equal(env.RELEASE_TAG, `v${version}`, m))
  }

  // A floor, for the same reason every other gate in this repository has one: a refactor that made
  // the site patterns stop matching would otherwise leave this script passing while comparing almost
  // nothing.
  //
  // Lowered 20 -> 18 when the manual changelog was removed: release notes are generated from commit
  // history (`generate_release_notes` in release.yml), so the two checks that asserted a dated
  // CHANGELOG section are gone along with the file. The floor tracks the checks that remain, and
  // re-measuring it is the only honest way to keep it meaningful.
  // Includes three independent checks for each of the eight tracked platform workspaces.
  const MIN_CHECKS = 52
  assert.ok(
    checks >= MIN_CHECKS,
    `only performed ${checks} version comparisons, expected at least ${MIN_CHECKS}`,
  )
  return { version, checks }
}

runAsGate(import.meta.url, () => {
  const { version, checks } = checkVersions()
  return { status: 0, lines: [`ok: ${checks} version sites all agree on ${version}`] }
}, 'release versions')
