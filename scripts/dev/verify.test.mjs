import assert from 'node:assert/strict'
import { execFileSync } from "node:child_process"
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs"

import { basename, join } from "node:path"
import { test } from 'node:test'
import { LANES, pause, commands, main, pushCommits, rustChanged, withLock, withSnapshot } from "./verify.mjs"
import { coverage } from '../check/check-docstrings.mjs'
import { oid, zero, git, fixture, stageLink, repoPath } from "../../npm/test/support/verify.mjs"
import { gitEnvironment } from '../../npm/test/support/git.mjs'

test('CI jobs consuming the docstring parser install locked dependencies before their tests', () => {
  const workflow = readFileSync(repoPath('.github/workflows/ci.yml'), 'utf8')
  for (const [job, command] of [['lint', 'test:dev-checks'], ['quality-gates', 'check:coverage:js']]) {
    const section = workflow.split(`\n  ${job}:\n`)[1]?.split(/\n  [\w-]+:\n/)[0]
    assert.ok(section, `${job}: job exists`)
    const install = section.search(/^\s+- run: npm ci --force --ignore-scripts --no-audit --no-fund\s*$/m)
    const consumer = section.indexOf(`- run: npm run ${command}`)
    assert.ok(install >= 0 && consumer > install, `${job}: install dependencies before ${command}`)
  }
})

for (const [input, expected] of [
  ['', []],
  [`refs/heads/topic ${oid} refs/heads/topic ${zero}\n`, [oid]],
  [`refs/heads/topic ${zero} refs/heads/topic ${oid}`, []],
  [`a ${oid} b ${zero}\na ${oid} c ${oid}`, [oid]],
  [`a ${'b'.repeat(64)} b ${'0'.repeat(64)}`, ['b'.repeat(64)]],
]) test('push refs: '+JSON.stringify(input.slice(0, 20)), () => assert.deepEqual(pushCommits(input), expected))

for (const input of ['a not-an-oid b '+zero, 'a '+oid+' b nope', 'a '+oid+' b', 'extra a '+oid+' b '+zero]) {
  test('reject malformed ref input '+input.slice(0, 18), () => assert.throws(() => pushCommits(input), /Malformed/))
}

test('fast checks are compilation-free; full keeps every gate behind the static ones', () => {
  for (const profile of ['fast', 'full']) assert.deepEqual(commands(profile)[0], ['node', 'scripts/check/check-docstrings.mjs'])
  assert.equal(rustChanged(['fixtures/bad.test.ts']), false)
  for (const path of ['src/model.rs', 'Cargo.lock', 'Cargo.toml', 'scripts/check/check-coverage.mjs']) assert.equal(rustChanged([path]), true)
  // The fast step list is pinned exactly: absence is not provable by filtering for what
  // must not be there (a missing gate makes any "no X" filter pass), so the whole list --
  // fmt gated on rust, nothing that compiles in either spelling -- is the assertion.
  const statics = [
    'node scripts/check/check-docstrings.mjs',
    'npm run check:action-pins',
    'npm run check:release-workflow',
    'npm run check:versions',
    'npm run check:docs',
    'npm run check:names',
    'npm run skills:check',
  ]
  assert.deepEqual(commands('fast', true).map(step => step.join(' ')), [
    ...statics,
    'cargo fmt --all --check',
    'npm run test:dev-checks',
    'npm run test:check-lib',
  ])
  assert.deepEqual(commands('fast', false).map(step => step.join(' ')), [...statics, 'npm run test:dev-checks', 'npm run test:check-lib'])
  const full = commands('full').map(step => step.join(' '))
  assert.ok(full.includes('cargo fmt --all --check'))
  assert.ok(full.includes('cargo clippy --all-targets --all-features --locked'))
  assert.ok(full.includes('cargo doc --no-deps --document-private-items --locked'))
  assert.ok(full.includes('npm run check'))
  // The Rust suite runs once: the coverage gate runs every test target, so it replaces
  // `cargo test` when coverage is selected, and plain `cargo test` runs otherwise.
  assert.ok(full.includes('npm run check:coverage:rust'))
  assert.equal(full.includes('cargo test --all-targets --all-features --locked'), false)
  const withoutRust = commands('full', false).map(step => step.join(' '))
  assert.equal(withoutRust.includes('npm run check:coverage:rust'), false)
  assert.ok(withoutRust.includes('cargo test --all-targets --all-features --locked'))
  assert.throws(() => commands('unknown'), /Unknown/)
})

test('full checks front-load the static gates and never repeat a compile-class step', () => {
  const manifest = JSON.parse(readFileSync(new URL('../../package.json', import.meta.url), 'utf8'))
  const chain = manifest.scripts.check.split(' && ')
  const full = commands('full').map(step => step.join(' '))
  // The static gates deliberately run twice: once as the fail-fast prefix, once inside
  // `npm run check` (seconds each, idempotent). Everything that compiles or analyzes a
  // corpus runs exactly once.
  for (const step of ['cargo fmt --all --check', 'cargo clippy --all-targets --all-features --locked', 'cargo doc --no-deps --document-private-items --locked', 'npm run check', 'npm run check:coverage:rust']) {
    assert.equal(full.filter(other => other === step).length, 1, step + ' runs exactly once')
  }
  // The suite runs before the npm chain: test failures are the most frequent, so they surface
  // before the corpus gates spend their minutes.
  assert.ok(full.indexOf('npm run check:coverage:rust') < full.indexOf('npm run check'))
  for (const gate of ['check:action-pins', 'check:release-workflow', 'check:versions', 'check:docs', 'check:names', 'skills:check']) {
    assert.ok(chain.includes('npm run ' + gate), gate + ' is part of the check chain')
    // Presence first: a missing gate has index -1, which would compare "before" Clippy and
    // pass an ordering-only assertion.
    assert.ok(full.includes('npm run ' + gate), gate + ' leads the full profile')
    // Fail-fast: every static gate precedes the first compile-class step, so its failure
    // costs seconds instead of a dependency-tree build.
    assert.ok(full.indexOf('npm run ' + gate) < full.indexOf('cargo clippy --all-targets --all-features --locked'), gate + ' precedes Clippy')
  }
  assert.ok(commands('fast', false).some(step => step.join(' ') === 'npm run check:names'))
})

test('docstring pre-check uses staged bytes even when the working file has documentation', () => fixture(root => {
  writeFileSync(join(root, 'case.rs'), 'fn missing() {}\n')
  git(root, 'add', 'case.rs')
  writeFileSync(join(root, 'case.rs'), '/// Perform the operation.\nfn missing() {}\n')
  assert.throws(() => main(['pre-commit'], { root, env: gitEnvironment(), print() {}, check(snapshot, steps) {
    assert.equal(steps[0][1], 'scripts/check/check-docstrings.mjs')
    const report = coverage(snapshot, readFileSync(steps[0][3], 'utf8'))
    assert.equal(report.functions.length, 1)
    if (!report.passed) throw new Error('missing staged docstring')
  } }), /missing staged docstring/)
}))

test('docstring pre-check uses proposed commit bytes despite documented unstaged edits', () => fixture(root => {
  writeFileSync(join(root, 'case.rs'), 'fn missing() {}\n')
  git(root, 'add', 'case.rs')
  git(root, '-c', 'core.hooksPath=/dev/null', 'commit', '--quiet', '-m', 'fixture missing docs')
  const proposed = git(root, 'rev-parse', 'HEAD')
  writeFileSync(join(root, 'case.rs'), '/// Perform the operation.\nfn missing() {}\n')
  assert.throws(() => main(['pre-push'], { root, env: gitEnvironment(), input: `refs/heads/topic ${proposed} refs/heads/topic ${zero}`, print() {}, check(snapshot, steps) {
    assert.equal(steps[0][1], 'scripts/check/check-docstrings.mjs')
    const report = coverage(snapshot, readFileSync(steps[0][3], 'utf8'))
    assert.equal(report.functions.length, 1)
    if (!report.passed) throw new Error('missing committed docstring')
  } }), /missing committed docstring/)
}))

test('docstring scope and exported bytes use the same alternate index', () => fixture(root => {
  const env = { ...gitEnvironment(), GIT_INDEX_FILE: join(root, '.git/alternate-index') }
  execFileSync('git', ['read-tree', 'HEAD'], { cwd: root, env })
  writeFileSync(join(root, 'case.rs'), 'fn missing() {}\n')
  execFileSync('git', ['add', 'case.rs'], { cwd: root, env })
  assert.throws(() => main(['pre-commit'], { root, env, print() {}, check(snapshot, steps) {
    const report = coverage(snapshot, readFileSync(steps[0][3], 'utf8'))
    assert.equal(report.functions.length, 1)
    if (!report.passed) throw new Error('missing alternate-index docstring')
  } }), /missing alternate-index docstring/)
}))

test('snapshot checks the staged bytes and excludes dirty and untracked inputs', () => fixture(root => {
  writeFileSync(join(root, 'source.txt'), 'staged\n')
  git(root, 'add', 'source.txt')
  writeFileSync(join(root, 'source.txt'), 'unstaged\n')
  writeFileSync(join(root, 'private.local.md'), 'not staged')
  let saved
  withSnapshot(root, null, snapshot => {
    saved = snapshot
    assert.equal(readFileSync(join(snapshot, 'source.txt'), 'utf8'), 'staged\n')
    assert.equal(existsSync(join(snapshot, 'private.local.md')), false)
    assert.equal(git(snapshot, 'ls-files'), 'source.txt')
  }, gitEnvironment())
  assert.equal(existsSync(saved), false)
  assert.equal(readFileSync(join(root, 'source.txt'), 'utf8'), 'unstaged\n')
  assert.match(git(root, 'diff', '--cached'), /staged/)
}))

test('the snapshot preserves its launcher directory and refuses an existing export', () => fixture(root => {
  const work = join(root, 'launcher')
  const driver = join(work, 'verify.mjs')
  const source = join(work, 'source')
  mkdirSync(work)
  writeFileSync(driver, 'export {}\n')
  const options = { work, launcherOwned: true }
  withSnapshot(root, null, snapshot => {
    assert.equal(snapshot, source)
    assert.equal(readFileSync(join(snapshot, 'source.txt'), 'utf8'), 'committed\n')
  }, gitEnvironment(), options)
  assert.equal(existsSync(source), false)
  assert.equal(readFileSync(driver, 'utf8'), 'export {}\n')
  mkdirSync(source)
  writeFileSync(join(source, 'owned.txt'), 'keep\n')
  assert.throws(() => withSnapshot(root, null, () => assert.fail(), gitEnvironment(), options), { code: 'EEXIST' })
  assert.equal(readFileSync(join(source, 'owned.txt'), 'utf8'), 'keep\n')
}))

test('snapshot exports skip-worktree entries without changing the original index', () => fixture(root => {
  writeFileSync(join(root, 'omitted.txt'), 'indexed bytes\n')
  git(root, 'add', 'omitted.txt')
  git(root, '-c', 'core.hooksPath=/dev/null', 'commit', '--quiet', '-m', 'indexed file')
  const commit = git(root, 'rev-parse', 'HEAD')
  git(root, 'update-index', '--skip-worktree', 'omitted.txt')
  rmSync(join(root, 'omitted.txt'))
  const before = git(root, 'ls-files', '--stage', '-v')
  const indexBytes = readFileSync(join(root, '.git/index'))
  assert.match(git(root, 'ls-files', '-v', 'omitted.txt'), /^S /)
  for (const revision of [null, commit]) withSnapshot(root, revision, snapshot => {
    assert.equal(readFileSync(join(snapshot, 'omitted.txt'), 'utf8'), 'indexed bytes\n')
  }, gitEnvironment())
  assert.equal(existsSync(join(root, 'omitted.txt')), false)
  assert.equal(git(root, 'ls-files', '--stage', '-v'), before)
  assert.deepEqual(readFileSync(join(root, '.git/index')), indexBytes)
}))

for (const sparseIndex of [false, true]) test(`sparse-checkout snapshots export files outside the selected directory (sparse index: ${sparseIndex})`, () => fixture(root => {
  for (const directory of ['selected', 'excluded']) {
    mkdirSync(join(root, directory))
    writeFileSync(join(root, directory, 'input.txt'), `${directory} indexed bytes\n`)
  }
  git(root, 'add', '.')
  git(root, '-c', 'core.hooksPath=/dev/null', 'commit', '--quiet', '-m', 'sparse inputs')
  const commit = git(root, 'rev-parse', 'HEAD')
  git(root, 'sparse-checkout', 'set', sparseIndex ? '--sparse-index' : '--no-sparse-index', 'selected')
  assert.equal(existsSync(join(root, 'excluded/input.txt')), false)
  const before = git(root, 'ls-files', '--stage', '-v')
  const indexBytes = readFileSync(join(root, '.git/index'))
  for (const revision of [null, commit]) withSnapshot(root, revision, snapshot => {
    assert.equal(readFileSync(join(snapshot, 'excluded/input.txt'), 'utf8'), 'excluded indexed bytes\n')
    assert.equal(readFileSync(join(snapshot, 'selected/input.txt'), 'utf8'), 'selected indexed bytes\n')
  }, gitEnvironment())
  assert.equal(existsSync(join(root, 'excluded/input.txt')), false)
  assert.equal(git(root, 'ls-files', '--stage', '-v'), before)
  assert.deepEqual(readFileSync(join(root, '.git/index')), indexBytes)
  assert.equal(git(root, 'sparse-checkout', 'list'), 'selected')
}))

test('push snapshot checks the proposed older commit rather than current HEAD/index', () => fixture(root => {
  const old = git(root, 'rev-parse', 'HEAD')
  writeFileSync(join(root, 'source.txt'), 'new commit\n')
  git(root, 'add', 'source.txt')
  git(root, '-c', 'core.hooksPath=/dev/null', 'commit', '--quiet', '-m', 'later')
  writeFileSync(join(root, 'source.txt'), 'staged\n')
  git(root, 'add', 'source.txt')
  withSnapshot(root, old, snapshot => assert.equal(readFileSync(join(snapshot, 'source.txt'), 'utf8'), 'committed\n'), gitEnvironment())
  assert.match(git(root, 'diff', '--cached'), /staged/)
}))

for (const kind of ['absolute', 'relative', 'chain', 'directory', 'dangling', 'cycle']) {
  test(`snapshot rejects ${kind} symlinks before checks run`, { skip: process.platform === 'win32' && 'Git symlink checkout requires Windows symlink privileges' }, () => fixture(root => {
    const external = join(root, 'source.txt')
    const target = kind === 'relative' ? `../../${basename(root)}/source.txt`
      : kind === 'directory' ? root
      : kind === 'dangling' ? 'missing.txt'
      : kind === 'cycle' ? 'Cargo.toml'
      : external
    if (kind === 'chain') stageLink(root, 'alias', external)
    stageLink(root, 'Cargo.toml', kind === 'chain' ? 'alias' : target)
    git(root, '-c', 'core.hooksPath=/dev/null', 'commit', '--quiet', '-m', 'staged links')
    const commit = git(root, 'rev-parse', 'HEAD')
    writeFileSync(external, 'unstaged external bytes\n')
    const before = git(root, 'status', '--porcelain')
    for (const revision of [null, commit]) {
      let called = false
      assert.throws(() => withSnapshot(root, revision, () => { called = true }, gitEnvironment()), /Snapshot symlink/)
      assert.equal(called, false)
    }
    assert.equal(readFileSync(external, 'utf8'), 'unstaged external bytes\n')
    assert.equal(git(root, 'status', '--porcelain'), before)
  }))
}

test('snapshot internal symlinks read staged bytes through nested directories and chains', { skip: process.platform === 'win32' && 'Git symlink checkout requires Windows symlink privileges' }, () => fixture(root => {
  stageLink(root, 'nested/alias', '../source.txt')
  stageLink(root, 'Cargo.toml', 'nested/alias')
  git(root, '-c', 'core.hooksPath=/dev/null', 'commit', '--quiet', '-m', 'internal links')
  const commit = git(root, 'rev-parse', 'HEAD')
  writeFileSync(join(root, 'source.txt'), 'unstaged bytes\n')
  for (const revision of [null, commit]) withSnapshot(root, revision, snapshot => {
    assert.equal(readFileSync(join(snapshot, 'Cargo.toml'), 'utf8'), 'committed\n')
  }, gitEnvironment())
}))

test('failing snapshot check restores state and removes temporary source', () => fixture(root => {
  let saved
  assert.throws(() => withSnapshot(root, null, snapshot => { saved = snapshot; throw new Error('rejected') }, gitEnvironment()), /rejected/)
  assert.equal(existsSync(saved), false)
  assert.equal(git(root, 'status', '--porcelain'), '')
  assert.throws(() => withSnapshot(root, 'does-not-exist', () => assert.fail(), gitEnvironment()), /Command failed/)
}))

test('four lanes run at once, a fifth is refused, and lanes are removed on success and failure', () => fixture(root => {
  const common = join(root, '.git')
  assert.equal(LANES, 4)
  const name = lane => lane === 0 ? 'delivery-check.lock' : `delivery-check.lock.${lane}`
  const nest = lane => withLock(common, taken => {
    assert.equal(taken, lane)
    assert.match(readFileSync(join(common, name(lane), 'owner'), 'utf8'), /^pid=/)
    if (lane + 1 < LANES) nest(lane + 1)
    else assert.throws(() => withLock(common, () => assert.fail()), /every lane.*delivery-check\.lock, .*delivery-check\.lock\.3\./)
  })
  nest(0)
  for (let lane = 0; lane < LANES; lane++) assert.equal(existsSync(join(common, name(lane))), false, name(lane))
  assert.throws(() => withLock(common, () => { throw new Error('failed') }), /failed/)
  assert.equal(existsSync(join(common, 'delivery-check.lock')), false)
}))

test('the default pause blocks for the time it is given', () => {
  const start = performance.now()
  pause(20)
  assert.ok(performance.now() - start >= 15)
})
