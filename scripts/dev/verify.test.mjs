import assert from 'node:assert/strict'
import { execFileSync, spawnSync } from 'node:child_process'
import { chmodSync, existsSync, lstatSync, mkdirSync, mkdtempSync, realpathSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { basename, delimiter, dirname, join, resolve, sep } from 'node:path'
import { test } from 'node:test'
import { LANES, changedPaths, cleanEnvironment, crateLayout, rootModules, laneShare, pause, commands, hookCommands, hookScope, installHooks, main, pruneLogs, pushCommits, quickChange, quickCommands, quickRustTests, repositoryKey, runSteps, rustChanged, windowsSensitive, withLock, withNodeModules, withSnapshot, withTargetCache } from './verify.mjs'
import { coverage } from '../check/check-docstrings.mjs'

const oid = 'a'.repeat(40)
const zero = '0'.repeat(40)

test('CI jobs consuming the docstring parser install locked dependencies before their tests', () => {
  const workflow = readFileSync(resolve('.github/workflows/ci.yml'), 'utf8')
  for (const [job, command] of [['lint', 'test:dev-checks'], ['quality-gates', 'check:coverage:js']]) {
    const section = workflow.split(`\n  ${job}:\n`)[1]?.split(/\n  [\w-]+:\n/)[0]
    assert.ok(section, `${job}: job exists`)
    const install = section.search(/^\s+- run: npm ci --force --ignore-scripts --no-audit --no-fund\s*$/m)
    const consumer = section.indexOf(`- run: npm run ${command}`)
    assert.ok(install >= 0 && consumer > install, `${job}: install dependencies before ${command}`)
  }
})
/**
 * Run a fixture Git command without a shell, capturing output and propagating errors.
 * @param {string} root Fixture repository directory.
 * @param {...string} args Git arguments.
 * @returns {string} Trimmed stdout.
 */
const git = (root, ...args) => execFileSync('git', args, { cwd: root, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] }).trim()
/**
 * Supply a committed temporary repository to a synchronous test and always remove it.
 * Fixture commits bypass hooks so they cannot invoke the developer's hook configuration.
 * @template T
 * @param {(root: string) => T} body Synchronous fixture test.
 * @returns {T} The test's result; errors propagate after cleanup.
 */
function fixture(body) {
  const root = realpathSync(mkdtempSync(join(tmpdir(), 'dev-check-test-')))
  try {
    git(root, 'init', '--quiet')
    git(root, 'config', 'user.email', 'checks@example.invalid')
    git(root, 'config', 'user.name', 'Developer Checks')
    writeFileSync(join(root, 'source.txt'), 'committed\n')
    git(root, 'add', 'source.txt')
    git(root, '-c', 'core.hooksPath=/dev/null', 'commit', '--quiet', '-m', 'fixture')
    return body(root)
  } finally { rmSync(root, { recursive: true, force: true }) }
}

/** Run body with a fake gitleaks first on PATH, so hook tests do not need the installed scanner. */
function withGitleaks(status, body) {
  const bin = mkdtempSync(join(tmpdir(), 'dev-check-gitleaks-'))
  try {
    writeFileSync(join(bin, 'gitleaks'), `#!/bin/sh\necho "fake gitleaks exit ${status}" >&2\nexit ${status}\n`, { mode: 0o755 })
    return body({ ...process.env, PATH: `${bin}${delimiter}${process.env.PATH}` })
  } finally { rmSync(bin, { recursive: true, force: true }) }
}

/**
 * Stage a symlink blob directly, without creating a link in the fixture worktree.
 * @param {string} root Fixture repository directory.
 * @param {string} path Repository-relative index entry.
 * @param {string} target Symlink target stored verbatim in Git.
 * @returns {void}
 */
function stageLink(root, path, target) {
  const blob = execFileSync('git', ['hash-object', '-w', '--stdin'], { cwd: root, input: target, encoding: 'utf8', stdio: ['pipe', 'pipe', 'pipe'] }).trim()
  git(root, 'update-index', '--add', '--cacheinfo', `120000,${blob},${path}`)
}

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
  assert.throws(() => main(['pre-commit'], { root, print() {}, check(snapshot, steps) {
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
  assert.throws(() => main(['pre-push'], { root, input: `refs/heads/topic ${proposed} refs/heads/topic ${zero}`, print() {}, check(snapshot, steps) {
    assert.equal(steps[0][1], 'scripts/check/check-docstrings.mjs')
    const report = coverage(snapshot, readFileSync(steps[0][3], 'utf8'))
    assert.equal(report.functions.length, 1)
    if (!report.passed) throw new Error('missing committed docstring')
  } }), /missing committed docstring/)
}))

test('docstring scope and exported bytes use the same alternate index', () => fixture(root => {
  const env = { ...process.env, GIT_INDEX_FILE: join(root, '.git/alternate-index') }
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
  })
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
  }, process.env, options)
  assert.equal(existsSync(source), false)
  assert.equal(readFileSync(driver, 'utf8'), 'export {}\n')
  mkdirSync(source)
  writeFileSync(join(source, 'owned.txt'), 'keep\n')
  assert.throws(() => withSnapshot(root, null, () => assert.fail(), process.env, options), { code: 'EEXIST' })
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
  })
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
  })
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
  withSnapshot(root, old, snapshot => assert.equal(readFileSync(join(snapshot, 'source.txt'), 'utf8'), 'committed\n'))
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
      assert.throws(() => withSnapshot(root, revision, () => { called = true }), /Snapshot symlink/)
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
  })
}))

test('failing snapshot check restores state and removes temporary source', () => fixture(root => {
  let saved
  assert.throws(() => withSnapshot(root, null, snapshot => { saved = snapshot; throw new Error('rejected') }), /rejected/)
  assert.equal(existsSync(saved), false)
  assert.equal(git(root, 'status', '--porcelain'), '')
  assert.throws(() => withSnapshot(root, 'does-not-exist', () => assert.fail()), /Command failed/)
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

test('a second push gets its own export and cache, and a manual run never takes lane 1', () => fixture(root => {
  const common = join(root, '.git')
  const env = { ...process.env }
  delete env.CARGO_TARGET_DIR
  delete env.CARGO_LLVM_COV_TARGET_DIR
  const key = repositoryKey(common)
  const seen = []
  const check = (snapshot, _steps, options) => { seen.push([snapshot, options.env.CARGO_TARGET_DIR, options.env.CARGO_BUILD_BUILD_DIR]) }
  const input = `ref ${git(root, 'rev-parse', 'HEAD')} remote ${zero}`
  const push = () => main(['pre-push'], { root, env, input, check, print: () => {} })
  push()
  withLock(common, push)
  const [[snapshot0, cache0], [snapshot1, cache1, build1]] = seen
  assert.equal(snapshot0, join(env.XDG_RUNTIME_DIR || tmpdir(), `vitest-dedup-hook-${key}`, 'source'))
  assert.equal(snapshot1, join(env.XDG_RUNTIME_DIR || tmpdir(), `vitest-dedup-hook-${key}-1`, 'source'))
  assert.equal(cache0, join(root, 'target/hook-snapshot', key))
  assert.equal(cache1, join(root, 'target/hook-snapshot', `${key}-1`))
  assert.equal(build1, cache1)
  mkdirSync(join(common, 'delivery-check.lock'))
  const lanes = []
  assert.throws(() => withLock(common, () => assert.fail(), { lanes: 1 }), /every lane/)
  withLock(common, lane => lanes.push(lane))
  assert.deepEqual(lanes, [1])
  rmSync(join(common, 'delivery-check.lock'), { recursive: true })
}))

test('a staged check does not take a build lane or create a Cargo cache', () => fixture(root => {
  const common = join(root, '.git')
  mkdirSync(join(common, 'delivery-check.lock'))
  writeFileSync(join(root, 'unstaged.txt'), 'working copy only\n')
  mkdirSync(join(root, 'scripts/dev'), { recursive: true })
  writeFileSync(join(root, 'scripts/dev/tool.mjs'), 'export {}\n')
  git(root, 'add', 'scripts/dev/tool.mjs')
  let checked = false
  main(['pre-commit'], { root, print() {}, check(snapshot, steps) {
    checked = true
    for (let lane = 1; lane < LANES; lane++) {
      assert.equal(existsSync(join(common, `delivery-check.lock.${lane}`)), false, `unexpected lock in lane ${lane}`)
    }
    assert.equal(readFileSync(join(snapshot, 'scripts/dev/tool.mjs'), 'utf8'), 'export {}\n')
    assert.equal(existsSync(join(snapshot, 'unstaged.txt')), false)
    assert.equal(existsSync(join(snapshot, 'target')), false)
    assert.ok(steps.length > 0)
    assert.equal(steps.some(step => /^test(?::|$)/.test(step.at(-1))), false)
  } })
  assert.ok(checked)
  assert.equal(existsSync(join(root, 'target')), false)
}))

test('staged exports honor XDG_RUNTIME_DIR and clean up after verification', () => fixture(root => {
  const runtime = mkdtempSync(join(tmpdir(), 'dev-check-runtime-'))
  try {
    let snapshot
    main(['pre-commit'], { root, env: { ...process.env, XDG_RUNTIME_DIR: runtime }, print() {}, check(source) {
      snapshot = source
      assert.equal(dirname(dirname(source)), runtime)
    } })
    assert.ok(snapshot)
    assert.equal(existsSync(snapshot), false)
  } finally { rmSync(runtime, { recursive: true, force: true }) }
}))

test('a run with one lane allowed takes only lane 0', () => fixture(root => {
  const common = join(root, '.git')
  withLock(common, () => {
    assert.throws(() => withLock(common, () => assert.fail(), { lanes: 1 }), /every lane/)
  })
}))

test('a busy repository queues instead of refusing, and gives up after its wait', () => fixture(root => {
  const common = join(root, '.git')
  const printed = []
  // Two lanes keep the case small; the lane count itself is pinned by the test above.
  const lanes = 2
  withLock(common, () => withLock(common, () => {
    let naps = 0
    const sleep = () => { if (++naps === 2) rmSync(join(common, 'delivery-check.lock.1'), { recursive: true }) }
    assert.equal(withLock(common, lane => `lane ${lane}`, { lanes, waitMs: 60_000, sleep, print: line => printed.push(line) }), 'lane 1')
    assert.equal(naps, 2)
    mkdirSync(join(common, 'delivery-check.lock.1'))
    let spent = 0
    assert.throws(() => withLock(common, () => assert.fail(), { lanes, waitMs: 10_000, sleep: () => { spent++ } }), /every lane/)
    assert.equal(spent, 2)
  }, { lanes }), { lanes })
  assert.deepEqual(printed, ['All 2 verification lanes are busy; waiting.'])
}))

test('hook environment removes original Git paths while preserving deliberate build flags', () => {
  const env = cleanEnvironment({ GIT_DIR: '/wrong', GIT_WORK_TREE: '/wrong', GIT_INDEX_FILE: '/wrong', GIT_COMMON_DIR: '/wrong', GIT_PREFIX: 'wrong', GIT_OBJECT_DIRECTORY: '/wrong', GIT_ALTERNATE_OBJECT_DIRECTORIES: '/wrong', GIT_CONFIG_PARAMETERS: "'core.hooksPath'='/wrong'", GIT_CONFIG_COUNT: '1', GIT_CONFIG_KEY_0: 'core.hooksPath', GIT_CONFIG_VALUE_0: '/wrong', PATH: 'preserved' })
  assert.deepEqual(env, { PATH: 'preserved' })
})

for (const [result, expected] of [[{ status: 1 }, /exit 1/], [{ status: null, signal: 'SIGTERM' }, /SIGTERM/], [{ error: new Error('missing tool') }, /missing tool/]]) {
  test('failed commands stop with bounded diagnostics '+String(expected), () => fixture(root => {
    const output = []
    let calls = 0
    assert.throws(() => runSteps(root, [['cargo', 'bad'], ['npm', 'never']], {
      logRoot: join(root, 'logs'), print: line => output.push(line),
      spawn: (_cmd, _args, options) => { calls++; writeFileSync(options.stdio[1], Array.from({ length: 200 }, (_, i) => `line ${i}`).join('\n')); return result },
    }), expected)
    assert.equal(calls, 1)
    assert.equal(output.length, 1)
    assert.equal(output[0].split('\n').length, 100)
    assert.match(output[0], /^line 100\n/)
  }))
}

test('successful command uses CI warnings and preserves supplied flags without streaming', () => fixture(root => {
  const output = []
  runSteps(root, [['cargo', 'clippy']], {
    logRoot: join(root, 'logs'), env: { RUSTFLAGS: '-C debuginfo=0', GIT_DIR: '/wrong' }, print: line => output.push(line),
    spawn: (cmd, args, options) => {
      assert.equal(cmd, 'cargo'); assert.deepEqual(args, ['clippy'])
      assert.equal(options.env.RUSTFLAGS, '-C debuginfo=0 -D warnings')
      assert.equal(options.env.RUSTDOCFLAGS, '-D warnings')
      assert.equal(options.env.GIT_DIR, undefined)
      assert.equal(options.stdio[1], options.stdio[2])
      return { status: 0 }
    },
  })
  assert.deepEqual(output, ['PASS cargo clippy'])
}))

test('a successful Rust coverage inventory step makes its advisory visible', () => fixture(root => {
  const output = []
  const advisory = 'Rust coverage inventory advisory for src/new.rs\n'
  runSteps(root, [['node', 'scripts/check/check-coverage.mjs', '--rust-inventory']], {
    logRoot: join(root, 'logs'), print: line => output.push(line),
    spawn: (_cmd, _args, options) => { writeFileSync(options.stdio[1], advisory); return { status: 0 } },
  })
  assert.ok(output.join('\n').includes(advisory.trim()))
}))

test('the run summary records each step, survives a failure, and carries the run metadata', () => fixture(root => {
  const logRoot = join(root, 'logs')
  let clock = 1_000
  const times = { a: 2_500, b: 250 }
  assert.throws(() => runSteps(root, [['node', 'a'], ['node', 'b'], ['node', 'never']], {
    logRoot, meta: { mode: 'pre-push', scope: ['rust'], reason: 'remote head' }, print() {},
    now: () => clock,
    spawn: (_cmd, [name]) => { clock += times[name]; return name === 'b' ? { status: 3 } : { status: 0 } },
  }), /node b failed \(exit 3\)/)
  const summary = JSON.parse(readFileSync(join(logRoot, 'summary.json'), 'utf8'))
  assert.deepEqual(summary, {
    mode: 'pre-push', scope: ['rust'], reason: 'remote head',
    steps: [{ command: 'node a', seconds: 2.5, status: 0 }, { command: 'node b', seconds: 0.25, status: 3 }],
  })
  const startFailure = join(root, 'start-failure')
  assert.throws(() => runSteps(root, [['node', 'x']], { logRoot: startFailure, print() {}, spawn: () => ({ error: new Error('boom') }) }), /boom/)
  assert.deepEqual(JSON.parse(readFileSync(join(startFailure, 'summary.json'), 'utf8')).steps.map(step => step.status), ['error: boom'])
}))

test('a lane gets its share of the host, never less than one', () => {
  assert.equal(laneShare(8, 2), 4)
  assert.equal(laneShare(7, 2), 3)
  assert.equal(laneShare(1, 2), 1)
  assert.equal(laneShare(8, 4), 2)
  assert.ok(laneShare() >= 1)
})

test('hooks size jobs and test threads per lane, and keep the caller\'s values', () => fixture(root => {
  const seen = []
  const check = (_snapshot, _steps, { env }) => seen.push([env.CARGO_BUILD_JOBS, env.RUST_TEST_THREADS])
  const input = `ref ${git(root, 'rev-parse', 'HEAD')} remote ${zero}`
  main(['pre-push'], { root, input, check, print() {}, env: { ...process.env, CARGO_BUILD_JOBS: '', RUST_TEST_THREADS: '' } })
  main(['pre-push'], { root, input, check, print() {}, env: { ...process.env, CARGO_BUILD_JOBS: '7', RUST_TEST_THREADS: '5' } })
  assert.deepEqual(seen, [[String(laneShare()), String(laneShare())], ['7', '5']])
}))

test('old run logs are pruned; recent runs and anything a run did not name are kept', () => fixture(root => {
  const logRoot = join(root, 'delivery-check-logs')
  const now = 100 * 24 * 60 * 60 * 1000
  const day = 24 * 60 * 60 * 1000
  const names = { old: `${now - 31 * day}-12`, edge: `${now - 30 * day}-13`, recent: `${now - day}-14`, other: 'notes', near: `${now - 40 * day}-x` }
  for (const name of Object.values(names)) mkdirSync(join(logRoot, name), { recursive: true })
  writeFileSync(join(logRoot, `${now - 50 * day}-15`), 'a file, not a run directory')
  assert.deepEqual(pruneLogs(logRoot, now), [names.old])
  for (const key of ['edge', 'recent', 'other', 'near']) assert.ok(existsSync(join(logRoot, names[key])), key)
  assert.ok(existsSync(join(logRoot, `${now - 50 * day}-15`)))
  assert.deepEqual(pruneLogs(join(root, 'missing'), now), [])
}))

test('installer respects existing hook managers and installs only for the current worktree', () => fixture(root => {
  assert.throws(() => installHooks(root), /Missing hook/)
  mkdirSync(join(root, '.githooks'))
  for (const name of ['pre-commit', 'pre-push']) writeFileSync(join(root, '.githooks', name), '#!/bin/sh\n')
  git(root, 'config', 'core.hooksPath', '/someone-else/hooks')
  assert.throws(() => installHooks(root), /preserved/)
  assert.equal(git(root, 'config', '--get', 'core.hooksPath'), '/someone-else/hooks')
  git(root, 'config', '--unset', 'core.hooksPath')
  const hookPath = installHooks(root)
  assert.equal(git(root, 'config', '--worktree', '--get', 'core.hooksPath'), hookPath)
  assert.equal(git(root, 'config', '--local', '--get', 'extensions.worktreeConfig'), 'true')
  assert.equal(installHooks(root), hookPath)
}))

test('pre-commit checks staged Rust, pre-push checks the specified commit, and deletion skips', () => fixture(root => {
  const output = []; const snapshots = []
  const env = { ...process.env }
  delete env.CARGO_TARGET_DIR
  delete env.CARGO_LLVM_COV_TARGET_DIR
  const hookCache = join(root, 'target/hook-snapshot', repositoryKey(join(root, '.git')))
  const check = (snapshot, steps, options) => {
    snapshots.push(snapshot)
    // Pre-commit compiles nothing (fmt only); pre-push runs the CI-like flow with Clippy.
    assert.ok(steps.some(step => step[1] === 'fmt'))
    if (snapshots.length === 1) assert.ok(!steps.some(step => step[1] === 'clippy'))
    else {
      assert.ok(steps.some(step => step[1] === 'clippy'))
      assert.equal(options.env.CARGO_TARGET_DIR, hookCache)
      assert.equal(options.env.CARGO_LLVM_COV_TARGET_DIR, join(hookCache, 'llvm-cov-target'))
    }
  }
  writeFileSync(join(root, 'test.rs'), 'fn main() {}\n'); git(root, 'add', 'test.rs')
  main(['pre-commit'], { root, env, check, print: line => output.push(line) })
  const revision = git(root, 'rev-parse', 'HEAD')
  main(['pre-push', 'origin', 'url'], { root, env, input: `ref ${revision} remote ${zero}`, check, print: line => output.push(line) })
  assert.equal(snapshots.length, 2)
  assert.ok(snapshots.every(p => !existsSync(p)))
  assert.notEqual(snapshots[0], snapshots[1])
  main(['pre-push'], { root, env, input: `ref ${zero} remote ${revision}`, check: () => assert.fail(), print: line => output.push(line) })
  assert.match(output.at(-1), /No commits/)
}))

test('hook snapshots build beneath the configured cache in a directory the checkout never uses', () => fixture(root => {
  // A snapshot's test binary bakes the export path; sharing the checkout's cache hands that
  // binary to a later checkout run after the export is gone (backlog D4). The coverage directory
  // is derived from the hook cache too, an instrumented binary being the same artifact class, and
  // so is Cargo's separate build directory: a shared one holds the fingerprints and deps that make
  // the target directory split meaningless (measured with a toy crate, cargo 1.98.1).
  const shared = join(root, 'shared-build')
  const env = { ...process.env, CARGO_TARGET_DIR: 'cache', CARGO_LLVM_COV_TARGET_DIR: 'coverage', CARGO_BUILD_BUILD_DIR: shared, CARGO_LLVM_COV_BUILD_DIR: shared }
  const key = repositoryKey(join(root, '.git'))
  const hookCache = join(root, 'cache/hook-snapshot', key)
  writeFileSync(join(root, 'test.rs'), 'fn main() {}\n'); git(root, 'add', 'test.rs')
  let checked = false
  const input = `ref ${git(root, 'rev-parse', 'HEAD')} remote ${zero}`
  main(['pre-push'], { root, env, input, print: () => {}, check: (snapshot, _steps, options) => {
    checked = true
    // The export stays outside the checkout, where no unstaged Cargo config or ignore file of the
    // caller's is an ancestor, in the private runtime directory when the platform has one.
    assert.equal(snapshot, join(env.XDG_RUNTIME_DIR || tmpdir(), `vitest-dedup-hook-${key}`, 'source'))
    assert.equal(options.env.CARGO_TARGET_DIR, hookCache)
    assert.equal(options.env.CARGO_BUILD_BUILD_DIR, hookCache)
    assert.equal(options.env.CARGO_LLVM_COV_TARGET_DIR, join(hookCache, 'llvm-cov-target'))
    assert.equal(options.env.CARGO_LLVM_COV_BUILD_DIR, join(hookCache, 'llvm-cov-target'))
    assert.equal(realpathSync(join(snapshot, 'target')), realpathSync(hookCache))
    assert.notEqual(realpathSync(join(snapshot, 'target')), realpathSync(join(root, 'cache')))
    // The export is private, as `mkdtemp`'s directory was before the path became fixed.
    if (process.platform !== 'win32') assert.equal(statSync(dirname(snapshot)).mode & 0o777, 0o700)
  } })
  assert.ok(checked)
  assert.ok(existsSync(hookCache), 'the hook cache outlives the run so dependencies stay warm')
  assert.equal(existsSync(join(root, 'coverage')), false)
  assert.equal(existsSync(join(root, 'shared-build')), false)
}))

test('one repository exports every hook snapshot to one cleared directory and one cache; another repository gets its own', () => fixture(root => fixture(other => {
  const seen = []; const caches = []
  const run = (where) => main(['pre-push'], { root: where, input: `ref ${git(where, 'rev-parse', 'HEAD')} remote ${zero}`, env: { ...process.env, CARGO_TARGET_DIR: join(root, 'external') }, print: () => {}, check: (snapshot, _steps, options) => {
    seen.push(snapshot); caches.push(options.env.CARGO_TARGET_DIR)
    assert.equal(existsSync(join(snapshot, 'leftover')), false, 'an interrupted run leaves nothing behind for the next export')
  } })
  run(root)
  // Simulate an interrupted run: the export directory survives with a file no checkout tracks.
  mkdirSync(seen[0], { recursive: true })
  writeFileSync(join(seen[0], 'leftover'), 'from a killed run')
  run(root)
  run(other)
  assert.equal(seen[0], seen[1])
  assert.notEqual(seen[0], seen[2])
  assert.ok(seen.every(p => !existsSync(p)))
  // Two clones pointed at one external cache still build apart: Cargo would otherwise let the
  // clone with older files reuse the other clone's binary once that export is gone.
  assert.equal(caches[0], caches[1])
  assert.notEqual(caches[0], caches[2])
  for (const cache of caches) assert.ok(cache.startsWith(join(root, 'external', 'hook-snapshot') + sep), cache)
})))

test('hook exports prefer the private runtime directory and fail clearly when the fixed directory is not ours', { skip: process.platform === 'win32' && 'POSIX permissions' }, () => fixture(root => {
  const runtime = join(root, 'runtime')
  mkdirSync(runtime)
  const env = { ...process.env, XDG_RUNTIME_DIR: runtime }
  const input = `ref ${git(root, 'rev-parse', 'HEAD')} remote ${zero}`
  let snapshot
  main(['pre-push'], { root, env, input, print: () => {}, check: s => { snapshot = s } })
  assert.equal(dirname(dirname(snapshot)), runtime)
  if (typeof process.getuid === 'function' && process.getuid() === 0) return
  // A directory at the fixed path that cannot be cleared stands in for one another user owns:
  // the run must name it and the remedy rather than export beside or into it.
  const taken = dirname(snapshot)
  mkdirSync(join(taken, 'held'), { recursive: true })
  chmodSync(taken, 0o500)
  try {
    assert.throws(() => main(['pre-push'], { root, env, input, print: () => {}, check: () => assert.fail('exported into a directory it could not prepare') }), /Cannot prepare the hook export directory .*XDG_RUNTIME_DIR or TMPDIR/)
  } finally { chmodSync(taken, 0o700) }
}))

test('manual profiles preserve configured caches; invalid usage fails', () => fixture(root => {
  main(['fast'], { root, env: { ...process.env, CARGO_TARGET_DIR: 'cache', CARGO_LLVM_COV_TARGET_DIR: 'coverage' }, print: () => {}, check: (cwd, _steps, options) => {
    assert.equal(cwd, root)
    assert.equal(options.env.CARGO_TARGET_DIR, join(root, 'cache'))
    assert.equal(options.env.CARGO_LLVM_COV_TARGET_DIR, join(root, 'coverage'))
  } })
  for (const args of [[], ['nope'], ['fast', 'extra']]) assert.throws(() => main(args, { root }), /Usage/)
}))

test('CLI reports invalid usage and exits nonzero', () => {
  const run = spawnSync(process.execPath, [resolve('scripts/dev/verify.mjs'), 'invalid'], { encoding: 'utf8' })
  assert.equal(run.status, 1)
  assert.match(run.stderr, /Usage/)
})


test('deleting staged Rust still counts as a Rust change', () => fixture(root => {
  writeFileSync(join(root, 'removed.rs'), 'fn main() {}\n')
  git(root, 'add', 'removed.rs')
  git(root, '-c', 'core.hooksPath=/dev/null', 'commit', '--quiet', '-m', 'Rust fixture')
  git(root, 'rm', 'removed.rs')
  main(['pre-commit'], { root, print: () => {}, check: (snapshot, steps) => {
    assert.equal(existsSync(join(snapshot, 'removed.rs')), false)
    // The deletion is a Rust change, so commit-time still formats; Clippy belongs to push.
    assert.ok(steps.some(step => step[1] === 'fmt'))
  } })
}))

test('main installer routes to worktree configuration', () => fixture(root => {
  mkdirSync(join(root, '.githooks'))
  for (const name of ['pre-commit', 'pre-push']) writeFileSync(join(root, '.githooks', name), '#!/bin/sh\n')
  const output = []
  main(['install'], { root, print: line => output.push(line) })
  assert.equal(git(root, 'config', '--worktree', '--get', 'core.hooksPath'), join(root, '.githooks'))
  assert.match(output[0], /Hooks installed/)
}))


test('cache alias reaches the built binary, is cleaned after failure, and preserves existing directories', () => fixture(root => {
  const cache = join(root, 'cache')
  mkdirSync(join(cache, 'release'), { recursive: true })
  writeFileSync(join(cache, 'release', 'built-binary'), 'current source')
  assert.throws(() => withTargetCache(root, cache, () => {
    assert.equal(readFileSync(join(root, 'target/release/built-binary'), 'utf8'), 'current source')
    throw new Error('gate failed')
  }), /gate failed/)
  assert.equal(existsSync(join(root, 'target')), false)
  withTargetCache(root, cache, () => assert.ok(existsSync(join(root, 'target'))))
  assert.equal(existsSync(join(root, 'target')), false)
  mkdirSync(join(root, 'target'))
  assert.throws(() => withTargetCache(root, cache, () => assert.fail()), /conflicts/)
  assert.ok(existsSync(join(root, 'target')))
  withTargetCache(root, join(root, 'target'), () => assert.ok(existsSync(join(root, 'target'))))
  assert.ok(existsSync(join(root, 'target')))
}))

for (const typeChange of [false, true]) test(`staged ${typeChange ? 'type changes' : 'Unicode paths'} still run Rust checks`, () => fixture(root => {
  const path = typeChange ? 'changed.rs' : '日本語.rs'
  writeFileSync(join(root, path), 'fn main() {}\n')
  git(root, 'add', path)
  if (typeChange) {
    git(root, '-c', 'core.hooksPath=/dev/null', 'commit', '--quiet', '-m', 'Rust source')
    const blob = execFileSync('git', ['hash-object', '-w', '--stdin'], { cwd: root, input: 'source.txt', encoding: 'utf8', stdio: ['pipe', 'pipe', 'pipe'] }).trim()
    git(root, 'update-index', '--cacheinfo', `120000,${blob},${path}`)
  }
  main(['pre-commit'], { root, print: () => {}, check: (_snapshot, steps) => assert.ok(steps.some(step => step[0] === 'cargo')) })
}))

test('snapshots see the checkout\'s node_modules only when it exists, and the alias never outlives the check', () => fixture(root => {
  // `npm run check` inside a snapshot reaches the title harness, which spawns the pinned Vitest
  // from node_modules; a snapshot of tracked files alone would fail every hook-driven push.
  const env = { ...process.env }
  delete env.CARGO_TARGET_DIR
  delete env.CARGO_LLVM_COV_TARGET_DIR
  const seen = []
  main(['pre-commit'], { root, env, print: () => {}, check: snapshot => seen.push(existsSync(join(snapshot, 'node_modules'))) })
  mkdirSync(join(root, 'node_modules'))
  writeFileSync(join(root, 'node_modules', 'marker'), 'installed\n')
  main(['pre-commit'], { root, env, print: () => {}, check: snapshot => seen.push(readFileSync(join(snapshot, 'node_modules', 'marker'), 'utf8')) })
  assert.deepEqual(seen, [false, 'installed\n'])
  const snapshot = join(root, 'snap')
  mkdirSync(snapshot)
  assert.throws(() => withNodeModules(snapshot, root, () => {
    assert.equal(readFileSync(join(snapshot, 'node_modules', 'marker'), 'utf8'), 'installed\n')
    throw new Error('gate failed')
  }), /gate failed/)
  assert.equal(existsSync(join(snapshot, 'node_modules')), false)
  assert.equal(readFileSync(join(root, 'node_modules', 'marker'), 'utf8'), 'installed\n')
}))

test('nested target caches are refused without creating checkout directories', () => fixture(root => {
  assert.throws(() => withTargetCache(root, join(root, 'target/custom'), () => assert.fail()), /target/)
  assert.equal(existsSync(join(root, 'target')), false)
}))

for (const profile of ['fast', 'full']) test(`${profile} uses a fresh default target without a symlink and preserves build output on failure`, () => fixture(root => {
  const target = join(root, 'target')
  const env = { ...process.env }
  delete env.CARGO_TARGET_DIR
  assert.equal(existsSync(target), false)
  let checked = false
  main([profile], { root, env, print: () => {}, check: (_root, _steps, options) => {
    checked = true
    assert.equal(options.env.CARGO_TARGET_DIR, target)
    assert.ok(lstatSync(target).isDirectory())
  } })
  assert.ok(checked)
  rmSync(target, { recursive: true })
  assert.throws(() => main([profile], { root, env, print: () => {}, check: () => {
    assert.ok(lstatSync(target).isDirectory())
    writeFileSync(join(target, 'built-output'), 'preserved')
    throw new Error('gate failed')
  } }), /gate failed/)
  assert.equal(readFileSync(join(target, 'built-output'), 'utf8'), 'preserved')
}))

test('conflicting absent caches are refused without creating directories or changing the target', () => fixture(root => {
  const target = join(root, 'target')
  const cache = join(root, 'absent/cache')
  mkdirSync(target)
  writeFileSync(join(target, 'sentinel'), 'preserved')
  assert.throws(() => withTargetCache(root, cache, () => assert.fail()), /conflicts/)
  assert.equal(existsSync(join(root, 'absent')), false)
  assert.equal(readFileSync(join(target, 'sentinel'), 'utf8'), 'preserved')
}))

for (const [from, to, rust] of [
  ['old.rs', 'new.txt', true],
  ['old.txt', 'new.rs', true],
  ['old.rs', 'new.rs', true],
  ['old.txt', 'new.txt', false],
  ['Cargo.toml', 'saved.txt', true],
  ['scripts/check/check-coverage.mjs', 'saved.mjs', true],
]) test(`staged rename ${from} to ${to} selects the required checks`, () => fixture(root => {
  mkdirSync(join(root, 'scripts/check'), { recursive: true })
  writeFileSync(join(root, from), 'unchanged content\n')
  git(root, 'add', from)
  git(root, '-c', 'core.hooksPath=/dev/null', 'commit', '--quiet', '-m', 'rename source')
  git(root, 'config', 'diff.renames', 'true')
  git(root, 'mv', from, to)
  assert.match(git(root, 'diff', '--cached', '--name-status'), /^R100\s/)
  main(['pre-commit'], { root, print: () => {}, check: (_snapshot, steps) => {
    assert.equal(steps.some(step => step[0] === 'cargo'), rust)
  } })
}))

for (const settings of [['XDG_RUNTIME_DIR', 'TMPDIR', 'TMP', 'TEMP'], ['TMPDIR', 'TMP', 'TEMP'], ['TMP', 'TEMP'], ['TMP'], ['TEMP']]) {
  test(`pre-commit preserves the arguments and temp selection with ${settings.join(', ')}`, () => fixture(root => {
    mkdirSync(join(root, 'scripts/dev'), { recursive: true })
    writeFileSync(join(root, 'scripts/dev/verify.mjs'), [
      "if (process.argv.slice(2).join(' ') !== 'pre-commit') { console.error('unsupported verifier arguments'); process.exit(7) }",
      'console.log(process.argv[1])',
    ].join('\n'))
    git(root, 'add', 'scripts/dev/verify.mjs')
    const run = withGitleaks(0, env => {
      for (const key of Object.keys(env)) if (/^(XDG_RUNTIME_DIR|TMPDIR|TMP|TEMP)$/i.test(key)) delete env[key]
      for (const key of settings) {
        env[key] = join(root, key)
        mkdirSync(env[key])
      }
      const expected = env.XDG_RUNTIME_DIR || execFileSync(process.execPath, ['-p', "require('node:os').tmpdir()"], { env, encoding: 'utf8' }).trim()
      const result = spawnSync('sh', [resolve('.githooks/pre-commit')], { cwd: root, encoding: 'utf8', env })
      assert.equal(result.status, 0, result.stderr)
      assert.equal(realpathSync(dirname(dirname(result.stdout.trim()))), realpathSync(expected))
      return result
    })
    assert.equal(existsSync(dirname(run.stdout.trim())), false)
  }))
}

test('pre-commit removes the staged export when the verifier is killed', {
  skip: process.platform === 'win32' && 'requires POSIX process signals',
}, () => fixture(root => {
  mkdirSync(join(root, 'scripts/dev'), { recursive: true })
  mkdirSync(join(root, 'scripts/check'), { recursive: true })
  const runtime = join(root, 'runtime')
  mkdirSync(runtime)
  const record = join(runtime, 'export-path')
  writeFileSync(join(root, 'scripts/dev/verify.mjs'), readFileSync(resolve('scripts/dev/verify.mjs')))
  writeFileSync(join(root, 'scripts/check/check-docstrings.mjs'), [
    "import { writeFileSync } from 'node:fs'",
    'writeFileSync(process.env.EXPORT_PATH, process.cwd())',
    "process.kill(process.ppid, 'SIGKILL')",
  ].join('\n'))
  git(root, 'add', 'scripts')
  const hook = resolve('.githooks/pre-commit')
  const run = withGitleaks(0, env => spawnSync('sh', [hook], {
    cwd: root, encoding: 'utf8', env: { ...env, XDG_RUNTIME_DIR: runtime, EXPORT_PATH: record },
  }))
  assert.notEqual(run.status, 0, run.stderr)
  const snapshot = readFileSync(record, 'utf8')
  const work = dirname(snapshot)
  assert.equal(dirname(work), runtime, 'the staged export must have one private parent below the runtime directory')
  assert.ok(basename(work).length <= `vitest-dedup-hook-${repositoryKey(join(root, '.git'))}`.length)
  assert.equal(existsSync(snapshot), false, 'the interrupted export was left behind')
}))

for (const mode of ['pre-commit', 'pre-push']) test(`${mode} loads the verifier from the snapshot despite unstaged replacement`, () => fixture(root => {
  mkdirSync(join(root, 'scripts/dev'), { recursive: true })
  writeFileSync(join(root, 'scripts/dev/verify.mjs'), "console.error('snapshot verifier rejected'); process.exit(7)\n")
  git(root, 'add', 'scripts/dev/verify.mjs')
  const hooks = resolve('.githooks')
  let args
  if (mode === 'pre-commit') args = ['-c', `core.hooksPath=${hooks}`, 'commit', '-m', 'must reject']
  else {
    git(root, '-c', 'core.hooksPath=/dev/null', 'commit', '--quiet', '-m', 'proposed verifier')
    const proposed = git(root, 'rev-parse', 'HEAD')
    git(root, 'init', '--bare', '--quiet', 'remote.git')
    args = ['-c', `core.hooksPath=${hooks}`, 'push', join(root, 'remote.git'), `${proposed}:refs/heads/topic`]
  }
  writeFileSync(join(root, 'scripts/dev/verify.mjs'), 'process.exit(0)\n')
  const run = withGitleaks(0, env => spawnSync('git', args, { cwd: root, encoding: 'utf8', env }))
  assert.notEqual(run.status, 0, run.stderr)
  assert.match(run.stderr, /snapshot verifier rejected/)
}))

test('pre-commit stops at a gitleaks finding before the verifier runs', () => fixture(root => {
  mkdirSync(join(root, 'scripts/dev'), { recursive: true })
  writeFileSync(join(root, 'scripts/dev/verify.mjs'), "console.error('snapshot verifier rejected'); process.exit(7)\n")
  git(root, 'add', 'scripts/dev/verify.mjs')
  const hooks = resolve('.githooks')
  const run = withGitleaks(1, env => spawnSync('git', ['-c', `core.hooksPath=${hooks}`, 'commit', '-m', 'must reject'], { cwd: root, encoding: 'utf8', env }))
  assert.notEqual(run.status, 0)
  assert.match(run.stderr, /fake gitleaks exit 1/)
  assert.doesNotMatch(run.stderr, /snapshot verifier rejected/)
}))

test('push hook uses each distinct proposed driver and skips deletion-only refs', () => fixture(root => {
  mkdirSync(join(root, 'scripts/dev'), { recursive: true })
  const revisions = []
  for (const name of ['first', 'second']) {
    writeFileSync(join(root, 'scripts/dev/verify.mjs'), `console.error('${name} proposed driver'); process.exit(0)\n`)
    git(root, 'add', 'scripts/dev/verify.mjs')
    git(root, '-c', 'core.hooksPath=/dev/null', 'commit', '--quiet', '-m', name)
    revisions.push(git(root, 'rev-parse', 'HEAD'))
  }
  writeFileSync(join(root, 'scripts/dev/verify.mjs'), 'process.exit(9)\n')
  git(root, 'init', '--bare', '--quiet', 'remote.git')
  const base = ['-c', `core.hooksPath=${resolve('.githooks')}`, 'push', join(root, 'remote.git')]
  const run = spawnSync('git', [...base, `${revisions[0]}:refs/heads/a`, `${revisions[0]}:refs/heads/b`, `${revisions[1]}:refs/heads/c`], { cwd: root, encoding: 'utf8' })
  assert.equal(run.status, 0, run.stderr)
  for (const name of ['first', 'second']) assert.equal(run.stderr.split(`${name} proposed driver`).length - 1, 1, run.stderr)
  const deletion = spawnSync('git', [...base, '--delete', 'a', 'b', 'c'], { cwd: root, encoding: 'utf8' })
  assert.equal(deletion.status, 0, deletion.stderr)
  assert.doesNotMatch(deletion.stderr, /proposed driver/)
}))

test('CLI entry runs through a directory alias rather than silently skipping checks', () => fixture(root => {
  const driver = join(root, 'driver')
  mkdirSync(driver)
  writeFileSync(join(driver, 'verify.mjs'), readFileSync(resolve('scripts/dev/verify.mjs')))
  withTargetCache(root, driver, () => {
    const run = spawnSync(process.execPath, [join(root, 'target/verify.mjs'), 'invalid'], { encoding: 'utf8' })
    assert.equal(run.status, 1, run.stderr)
    assert.match(run.stderr, /Usage/)
  })
}))

test('existing CI Rust flags keep their Cargo cache identity without weakening warnings', () => fixture(root => {
  for (const [flags, expected] of [
    ['-D warnings', '-D warnings'],
    ['-Dwarnings', '-Dwarnings'],
    ['-C debuginfo=0 -D warnings', '-C debuginfo=0 -D warnings'],
    ['-D warnings -A warnings', '-D warnings -A warnings -D warnings'],
  ]) {
    runSteps(root, [['cargo', 'clippy']], {
      logRoot: join(root, 'logs'), env: { RUSTFLAGS: flags }, print: () => {},
      spawn: (_cmd, _args, options) => { assert.equal(options.env.RUSTFLAGS, expected); assert.ok(/-D\s*warnings/.test(options.env.RUSTDOCFLAGS)); return { status: 0 } },
    })
  }
}))

/** Commit exact fixture files without invoking the developer's configured hooks. */
function commitChanges(root, files) {
  for (const [path, contents] of Object.entries(files)) {
    mkdirSync(dirname(join(root, path)), { recursive: true })
    writeFileSync(join(root, path), contents)
    git(root, 'add', '--', path)
  }
  git(root, '-c', 'core.hooksPath=/dev/null', 'commit', '--quiet', '-m', 'fixture change')
  return git(root, 'rev-parse', 'HEAD')
}

/** Capture the real hook dispatch plan over exported fixture bytes without running heavy tools. */
function plannedChecks(root, mode, input, focusedBase, envOverrides = {}) {
  const plans = []
  const env = { ...process.env, ...envOverrides }
  delete env.VITEST_DEDUP_HOOK_PROFILE
  if (focusedBase) env.VITEST_DEDUP_HOOK_PROFILE = `focused:${focusedBase}`
  main([mode], { root, input, env, print() {}, check(_snapshot, steps) { plans.push(steps.map(step => step.join(' '))) } })
  return plans
}

for (const mode of ['pre-commit', 'pre-push']) test(`${mode}: documentation-only changes select static checks without compiler or unrelated suites`, () => fixture(root => {
  const before = git(root, 'rev-parse', 'HEAD')
  const proposed = commitChanges(root, { 'README.md': '# Documentation\n' })
  if (mode === 'pre-commit') {
    writeFileSync(join(root, 'README.md'), '# Updated documentation\n')
    git(root, 'add', 'README.md')
  }
  const [steps] = plannedChecks(root, mode, `refs/heads/topic ${proposed} refs/heads/topic ${before}`)
  assert.ok(steps.includes('npm run check:docs'))
  assert.ok(steps.includes('npm run check:names'))
  for (const step of steps) assert.doesNotMatch(step, /^(cargo |npm (test$|run (check$|check:coverage|check:corpus|check:recall|test:)))/, step)
}))

test('incremental docs push skips earlier Rust work, but a new branch includes it', () => fixture(root => {
  const base = git(root, 'rev-parse', 'HEAD')
  git(root, 'update-ref', 'refs/remotes/origin/main', base)
  const remote = commitChanges(root, { 'src/lib.rs': 'pub fn value() {}\n' })
  const proposed = commitChanges(root, { 'README.md': '# Documentation\n' })
  const [incremental] = plannedChecks(root, 'pre-push', `refs/heads/topic ${proposed} refs/heads/topic ${remote}`)
  assert.equal(incremental.some(step => step.startsWith('cargo ')), false)
  const [initial] = plannedChecks(root, 'pre-push', `refs/heads/topic ${proposed} refs/heads/topic ${zero}`)
  assert.ok(initial.includes('npm run check:coverage:rust'))
  assert.equal(initial.includes('cargo test --all-targets --all-features --locked'), false, 'coverage runs the suite')
}))

for (const [paths, scopes, required] of [
  [['docs/development.md', 'skills/vitest-dedup/SKILL.md'], ['docs'], ['npm run check:docs', 'npm run skills:check']],
  [['.github/actions/vitest-dedup/index.js'], ['action'], ['npm run test:action']],
  [['npm/lib/launcher.mjs'], ['npm'], ['npm test', 'npm run pack:check']],
  [['scripts/release/release-comparison.mjs'], ['npm'], ['npm test', 'npm run pack:check', 'npm run test:check-lib']],
  [['scripts/dev/verify.mjs', '.githooks/pre-push'], ['tooling'], ['npm run test:dev-checks', 'npm run test:check-lib']],
  [['README.md', 'npm/test/launcher.test.mjs', '.github/actions/vitest-dedup/action.yml'], ['action', 'docs', 'npm'], ['npm run test:action', 'npm test', 'npm run pack:check']],
]) test(`local scope ${scopes.join('+')} selects relevant checks and preserves JS ratchets`, () => {
  assert.deepEqual(hookScope(paths), scopes)
  for (const mode of ['pre-commit', 'pre-push']) {
    const steps = hookCommands(mode, paths, 'scope.diff').map(step => step.join(' '))
    assert.equal(steps[0], 'node scripts/check/check-docstrings.mjs --diff-file scope.diff')
    for (const step of required) assert.equal(steps.includes(step), mode === 'pre-push' || scopes.join('+') === 'docs', step)
    assert.equal(steps.some(step => step.startsWith('cargo ')), false)
    const quality = mode === 'pre-push' && scopes.some(scope => scope !== 'docs')
    for (const gate of ['check:duplication', 'check:coverage:js']) assert.equal(steps.includes('npm run ' + gate), quality)
    assert.equal(new Set(steps).size, steps.length)
  }
})

/** The pre-push checks `paths` select, as command lines. */
const prePush = paths => hookCommands('pre-push', paths, 'scope.diff').map(step => step.join(' '))
const SLOW = ['cargo clippy', 'cargo test', 'cargo doc', 'cargo build', 'npm run check:coverage', 'npm run check:duplication', 'npm run check:corpus']

test('a workflow change compiles nothing and runs no slow gate', () => {
  for (const path of ['.github/workflows/ci.yml', '.github/workflows/mutants.yml', '.github/dependabot.yml']) {
    assert.deepEqual(hookScope([path]), ['ci'])
    const steps = prePush([path])
    assert.ok(steps.includes('npm run check:action-pins') && steps.includes('npm run check:release-workflow'))
    assert.ok(steps.includes('npm run test:dev-checks'))
    assert.ok(steps.includes('npm test'), 'npm/test reads the workflows')
    assert.equal(steps.some(step => SLOW.some(slow => step.startsWith(slow))), false, steps.join())
  }
})

test('documentation runs static checks only, at both hooks', () => {
  for (const mode of ['pre-commit', 'pre-push']) {
    const steps = hookCommands(mode, ['docs/development.md', 'README.md'], 'scope.diff').map(step => step.join(' '))
    assert.equal(steps.some(step => step.startsWith('cargo') || step.includes('test:')), false, steps.join())
  }
})

test('a gate script runs the corpus gates and no Rust suite', () => {
  assert.deepEqual(hookScope(['scripts/check/lib/collection-oracle.mjs']), ['gates'])
  const steps = prePush(['scripts/check/lib/collection-oracle.mjs'])
  for (const gate of ['check:corpus', 'check:recall', 'check:oracle', 'check:coverage:js']) assert.ok(steps.includes(`npm run ${gate}`), gate)
  assert.ok(steps.includes('cargo build --release --locked'))
  assert.equal(steps.some(step => /^cargo (?:test|clippy|doc)/.test(step)), false, steps.join())
  assert.equal(steps.includes('npm run check:coverage:rust'), false)
})

test('a fixture runs the corpus gates and the Rust tests that read it, and no lints or coverage', () => {
  assert.deepEqual(hookScope(['fixtures/recall/sample.test.ts']), ['fixtures'])
  const steps = prePush(['fixtures/recall/sample.test.ts'])
  for (const gate of ['check:corpus', 'check:recall', 'check:oracle']) assert.ok(steps.includes(`npm run ${gate}`), gate)
  assert.ok(steps.includes('cargo test --all-targets --all-features --locked'))
  assert.equal(steps.some(step => /^cargo (?:clippy|doc)/.test(step)), false, steps.join())
  assert.equal(steps.includes('npm run check:coverage:rust'), false)
})

test('focused push uses affected tests and debug corpus checks only for the requested Rust or fixture scope', () => fixture(root => {
  const env = { ...process.env }
  delete env.VITEST_DEDUP_HOOK_PROFILE
  const fixturePath = 'fixtures/oracle/duplicate-suites/cases.test.ts'
  const base = commitChanges(root, { 'src/lib.rs': 'mod demo;\n', 'src/demo.rs': 'pub fn example() {}\n', [fixturePath]: '// baseline\n' })
  git(root, 'update-ref', 'refs/remotes/origin/main', base)
  const focusOn = commit => ({ ...env, VITEST_DEDUP_HOOK_PROFILE: `focused:${commit}` })
  const focused = focusOn(base)
  const rust = commitChanges(root, { 'src/demo.rs': '#[cfg(windows)]\npub fn sample() {}\n' })
  const rustFollowup = commitChanges(root, { 'src/demo.rs': '#[cfg(windows)]\npub fn sample() {}\npub fn later() {}\n' })
  const restoredWindows = commitChanges(root, { 'src/demo.rs': 'pub fn later() {}\n' })
  git(root, 'checkout', '--quiet', '--detach', base)
  const fixtureHead = commitChanges(root, { [fixturePath]: '// owned fixture\n', 'docs/demo.md': 'Fixture notes\n' })
  const restoredFixture = commitChanges(root, { [fixturePath]: '// baseline\n', 'src/demo.rs': 'pub fn later() {}\n' })
  git(root, 'checkout', '--quiet', '--detach', fixtureHead)
  const mixed = commitChanges(root, { 'npm/launcher.mjs': 'export {}\n' })
  const rustAfterMixed = commitChanges(root, { 'src/demo.rs': 'pub fn later() {}\n' })
  git(root, 'checkout', '--quiet', '--detach', rust)
  const manifest = commitChanges(root, { 'Cargo.toml': '[package]\nname = "demo"\n' })
  git(root, 'checkout', '--quiet', '--detach', base)
  const testFixture = commitChanges(root, { 'tests/fixtures/conditional-namespace-load/sloppy-await-binding.txt': '// test fixture\n' })
  git(root, 'checkout', '--quiet', '--detach', base)
  const newerMain = commitChanges(root, { 'src/newer.rs': 'pub fn newer() {}\n' })
  git(root, 'checkout', '--quiet', '--detach', rustFollowup)
  git(root, '-c', 'core.hooksPath=/dev/null', 'merge', '--quiet', '--no-ff', '--no-edit', '--no-gpg-sign', '--no-verify-signatures', newerMain)
  const mergedMain = git(root, 'rev-parse', 'HEAD')
  const run = (revision, settings, { refs = ['refs/heads/topic'], remote = base } = {}) => {
    const input = refs.map(ref => `refs/heads/topic ${revision} ${ref} ${remote}`).join('\n')
    let commands
    main(['pre-push'], { root, env: settings, input, print() {}, check: (_snapshot, steps) => {
      commands = steps.map(step => step[2] === '--diff-file'
        ? [...step.slice(0, 3), readFileSync(step[3], 'utf8')].join(' ')
        : step.join(' '))
    } })
    assert.ok(commands?.length)
    return commands
  }
  const debug = join('target', 'debug', process.platform === 'win32' ? 'vitest-dedup.exe' : 'vitest-dedup')
  for (const revision of [rust, fixtureHead, testFixture]) {
    const ordinary = run(revision, env)
    assert.ok(ordinary.includes('npm run check:oracle'))
    const checks = run(revision, focused)
    for (const excluded of ['cargo build --release --locked', 'npm run check:coverage:rust', 'npm run check:oracle']) assert.ok(!checks.includes(excluded), excluded)
    assert.equal(new Set(checks).size, checks.length)
  }
  const build = 'cargo build --locked'
  const suite = 'cargo test --all-targets --all-features --locked'
  const debugCorpus = `node scripts/check/check-duplicates-corpus.mjs ${debug}`
  const debugRecall = `node scripts/check/check-recall.mjs ${debug}`
  const rustChecks = run(rust, focused)
  assert.ok(rustChecks.includes('node scripts/dev/cargo-tests.mjs lib demo'))
  for (const check of [debugCorpus, debugRecall]) {
    assert.ok(rustChecks.includes(build) && rustChecks.indexOf(check) > rustChecks.indexOf(build), check)
  }
  const fixtureChecks = [run(fixtureHead, focused), run(testFixture, focused), run(restoredFixture, focused, { remote: fixtureHead })]
  const restoredChecks = run(restoredWindows, focused, { remote: rustFollowup })
  assert.deepEqual(run(mixed, focused), run(mixed, env))
  assert.deepEqual(run(manifest, focused), run(manifest, env))
  const update = { remote: mixed }
  assert.deepEqual(run(rustAfterMixed, focused, update), run(rustAfterMixed, env, update))
  const newBranch = { remote: zero }
  assert.deepEqual(run(rust, focused, newBranch), run(rust, focused))
  const followup = run(rustFollowup, focused, { remote: rust })
  assert.ok(followup.includes(`node scripts/check/check-recall.mjs ${debug}`))
  assert.ok(followup.includes('cargo check --all-targets --all-features --locked --target x86_64-pc-windows-gnu'))
  for (const refs of [['refs/tags/other'], ['refs/heads/main'], ['refs/heads/topic', 'refs/heads/main']]) {
    assert.deepEqual(run(rust, focused, { refs }), run(rust, env, { refs }), refs.join(', '))
  }
  const rewrite = { remote: fixtureHead }
  assert.deepEqual(run(rust, focused, rewrite), run(rust, env, rewrite))
  git(root, 'update-ref', 'refs/remotes/origin/main', newerMain)
  const mergedChecks = run(mergedMain, focusOn(newerMain), { remote: rustFollowup })
  assert.deepEqual({
    fixtureSuites: fixtureChecks.map(steps => steps.includes(suite)
      && !steps.includes(build)
      && [debugCorpus, debugRecall].every(check => steps.indexOf(check) > steps.indexOf(suite))),
    afterMergingMain: mergedChecks.includes(debugRecall)
      && !mergedChecks.includes('npm run check:coverage:rust'),
    windowsRestore: restoredChecks.includes('cargo check --all-targets --all-features --locked --target x86_64-pc-windows-gnu'),
  }, { fixtureSuites: [true, true, true], afterMergingMain: true, windowsRestore: true })
  git(root, 'update-ref', '-d', 'refs/remotes/origin/main')
  assert.ok(run(rust, focused, newBranch).includes(debugRecall))
  const unknownBase = focusOn('1'.repeat(40))
  assert.deepEqual(run(rust, unknownBase), run(rust, env))
  git(root, 'checkout', '--quiet', '--detach', base)
  const forkMain = commitChanges(root, { 'Cargo.lock': '# fork dependency edit\n' })
  git(root, 'update-ref', 'refs/remotes/origin/main', forkMain)
  const forkTopic = commitChanges(root, { 'src/demo.rs': 'pub fn fork_topic() {}\n' })
  assert.deepEqual(run(forkTopic, { ...env, VITEST_DEDUP_HOOK_PROFILE: 'focused' }, newBranch), run(forkTopic, env, newBranch))
  assert.deepEqual(run(forkTopic, focused, newBranch), run(forkTopic, env, newBranch))
  assert.ok(run(forkTopic, focusOn(forkMain), newBranch).includes(debugRecall))
}))

test('verification subprocesses do not inherit the outer push profile', () => fixture(root => {
  const profile = `focused:${git(root, 'rev-parse', 'HEAD')}`
  const env = { VITEST_DEDUP_HOOK_PROFILE: profile, PATH: process.env.PATH }
  runSteps(root, [['npm', 'run', 'test:dev-checks']], {
    env, logRoot: join(root, 'logs'), print() {},
    spawn: (_command, _args, options) => {
      assert.equal(options.env.VITEST_DEDUP_HOOK_PROFILE, undefined)
      assert.equal(options.env.PATH, env.PATH)
      return { status: 0 }
    },
  })
  assert.equal(env.VITEST_DEDUP_HOOK_PROFILE, profile)
}))

test('the coverage gate script also runs Rust coverage', () => {
  assert.ok(prePush(['scripts/check/check-coverage.mjs']).includes('npm run check:coverage:rust'))
})

test('a developer tool runs its tests and no compile', () => {
  assert.deepEqual(hookScope(['scripts/dev/probe.mjs']), ['tooling'])
  const steps = prePush(['scripts/dev/probe.mjs'])
  assert.ok(steps.includes('npm run test:dev-checks'))
  assert.equal(steps.some(step => step.startsWith('cargo')), false)
})

test('Rust runs its lints, tests, corpus gates and coverage, not the packaging around the binary', () => {
  for (const path of ['src/model.rs', 'tests/example.rs', 'examples/depth.rs', 'Cargo.toml', 'Cargo.lock']) {
    assert.deepEqual(hookScope([path]), ['rust'])
    const steps = prePush([path])
    for (const step of ['cargo fmt --all --check', 'cargo clippy --all-targets --all-features --locked', 'cargo doc --no-deps --document-private-items --locked', 'cargo build --release --locked', 'npm run check:corpus', 'npm run check:recall', 'npm run verify:titles', 'npm run check:oracle', 'npm run check:behavior-runtime', 'npm run check:hooks-differential', 'npm run check:duplication', 'npm run check:coverage:rust']) assert.ok(steps.includes(step), step)
    for (const step of ['cargo test --all-targets --all-features --locked', 'npm test', 'npm run test:action', 'npm run test:dev-checks', 'npm run test:check-lib', 'npm run pack:check', 'npm run check:coverage:js', 'npm run check']) assert.equal(steps.includes(step), false, step)
    // The suite runs where `cargo test` did: before the corpus gates.
    assert.ok(steps.indexOf('npm run check:coverage:rust') < steps.indexOf('cargo build --release --locked'))
    assert.equal(hookCommands('pre-commit', [path]).some(step => /^cargo (?:clippy|test|build)/.test(step.join(' '))), false)
  }
})

test('every gate in npm run check is selected by some scope, so a new gate cannot be missed', () => {
  const { scripts } = JSON.parse(readFileSync(resolve('package.json'), 'utf8'))
  const selected = new Set(['README.md', '.github/workflows/ci.yml', '.github/actions/vitest-dedup/a.js', 'npm/a.mjs', 'scripts/dev/a.mjs', 'scripts/check/a.mjs', 'fixtures/a.test.ts', 'src/a.rs'].flatMap(path => prePush([path])))
  // Whole-history scanning and the closing note verify no change.
  const unscoped = new Set(['npm run check:secrets', 'npm run check:not-run'])
  const gates = scripts.check.split('&&').map(step => step.trim())
  assert.ok(gates.length >= 20, 'the chain was read')
  for (const gate of gates) assert.ok(selected.has(gate) || unscoped.has(gate), `${gate} has no scope`)
})

test('a mixed change selects each surface once', () => {
  assert.deepEqual(hookScope(['README.md', 'src/model.rs', 'fixtures/a.test.ts']), ['docs', 'fixtures', 'rust'])
  const steps = prePush(['README.md', 'src/model.rs', 'fixtures/a.test.ts', '.github/workflows/ci.yml'])
  assert.equal(new Set(steps).size, steps.length)
  assert.ok(steps.includes('npm run check:coverage:rust') && steps.includes('npm run check:coverage:js'))
})

/**
 * Every command `npm run <script>` reaches, expanding nested `npm run` commands. Only command
 * positions count: `check:not-run` prints text that names `cargo test` and `npm run mutants`.
 */
const npmChain = (script, scripts = JSON.parse(readFileSync(new URL('../../package.json', import.meta.url), 'utf8')).scripts, seen = new Set()) => {
  if (seen.has(script)) return []
  seen.add(script)
  const body = scripts[script]
  assert.equal(typeof body, 'string', `npm script ${script}`)
  const commands = body.split(/&&|\|\||;/).map(command => command.trim())
  return [...commands, ...commands.flatMap(command => /^npm run ([\w:.-]+)$/.exec(command)?.[1] ?? []).flatMap(name => npmChain(name, scripts, seen))]
}

test('the npm manifests run the whole npm chain, with the oracle it pins, and no Rust lint or test', () => {
  // The manifest pins the Vitest the oracle runs, so the corpus gates and their release build stay.
  const chain = npmChain('check')
  for (const gate of ['node scripts/check/check-collection-oracle.mjs', 'node scripts/check/check-duplicates-corpus.mjs', 'cargo build --release --locked']) assert.ok(chain.includes(gate), gate)
  for (const rust of ['cargo test', 'cargo clippy', 'cargo llvm-cov', 'npm run check:coverage:rust', 'npm run mutants']) assert.equal(chain.some(command => command.startsWith(rust)), false, rust)
  for (const path of ['package.json', 'package-lock.json']) {
    assert.deepEqual(hookScope([path]), ['node'])
    const steps = prePush([path])
    assert.ok(steps.includes('npm run check'), steps.join())
    assert.equal(steps.some(step => step.startsWith('cargo ')), false, steps.join())
    // The chain holds every npm gate; none runs a second time beside it.
    for (const step of ['npm test', 'npm run test:dev-checks', 'npm run check:corpus', 'npm run check:duplication', 'npm run check:coverage:js', 'npm run check:coverage:rust']) assert.equal(steps.includes(step), false, step)
    const commit = hookCommands('pre-commit', [path]).map(step => step.join(' '))
    assert.ok(commit.includes('npm run check:versions'))
    for (const step of ['npm test', 'npm run test:dev-checks', 'npm run check']) assert.equal(commit.includes(step), false, step)
  }
  // With a Rust change beside it, the Rust surface still runs its own checks.
  const mixed = prePush(['package.json', 'src/model.rs'])
  assert.ok(mixed.includes('npm run check') && mixed.includes('npm run check:coverage:rust') && mixed.includes('cargo clippy --all-targets --all-features --locked'), mixed.join())
  assert.equal(new Set(mixed).size, mixed.length)
})

for (const [path, scope] of [
  ['scripts/release/bump-version.mjs', 'npm'],
  ['scripts/vitest-harness/imported-forms/case.test.ts', 'gates'],
  ['action.yml', 'action'],
  ['codecov.yml', 'ci'],
  ['tests/fixtures/config-globs/vitest.config.ts', 'rust'],
]) test(`${path} has a scope of its own consumers: ${scope}`, () => {
  assert.deepEqual(hookScope([path]), [scope])
  assert.notDeepEqual(hookCommands('pre-push', [path]), commands('full'))
})

test('a fixture read only by Rust tests runs the suite without coverage', () => {
  const steps = prePush(['tests/fixtures/owned-exclusions.json'])
  assert.ok(steps.includes('cargo test --all-targets --all-features --locked'), steps.join())
  assert.equal(steps.includes('npm run check:coverage:rust'), false)
})

for (const path of ['.cargo/config.toml', 'new-script.sh', ' docs/guide.md', '\ndocs/guide.md', 'docs/README.md.rs', 'docs/data.json', 'src/data.json', 'build.rs', 'tests/data.json']) {
  test(`unknown or shared scope stays full: ${JSON.stringify(path)}`, () => {
    assert.deepEqual(hookScope(['README.md', path]), ['full'])
    assert.deepEqual(hookCommands('pre-push', [path]), commands('full'))
  })
}

test('empty scope remains static; unknown scope remains full', () => {
  assert.deepEqual(hookScope([]), [])
  assert.deepEqual(hookScope(null), ['full'])
  assert.ok(hookCommands('pre-push', null).some(step => step.join(' ') === 'npm run check:coverage:rust'))
  assert.equal(hookCommands('pre-push', []).some(step => step[0] === 'cargo'), false)
})

for (const name of [' docs/guide.md', '\ndocs/guide.md', 'src/空 白.rs']) test(`Git path decoding retains exact bytes: ${JSON.stringify(name)}`, () => fixture(root => {
  mkdirSync(dirname(join(root, name)), { recursive: true })
  writeFileSync(join(root, name), 'content\n')
  git(root, 'add', '--', name)
  const { paths } = changedPaths(root)
  assert.deepEqual(paths, [name])
  assert.deepEqual(hookScope(paths), name.endsWith('.rs') ? ['rust'] : ['full'])
}))

test('existing remote delta handles force updates and HEAD source refs without reading dirty HEAD', () => fixture(root => {
  const base = git(root, 'rev-parse', 'HEAD')
  const remote = commitChanges(root, { 'README.md': 'old docs\n' })
  git(root, 'checkout', '--quiet', '--detach', base)
  const proposed = commitChanges(root, { 'README.md': 'replacement docs\n' })
  commitChanges(root, { 'src/lib.rs': 'pub fn later() {}\n' })
  const [steps] = plannedChecks(root, 'pre-push', `HEAD ${proposed} refs/heads/topic ${remote}`)
  assert.ok(steps.includes('npm run check:docs'))
  assert.equal(steps.some(step => step.startsWith('cargo ')), false)
}))

for (const remote of [zero, oid]) test(`unavailable push baseline ${remote.slice(0, 4)} never narrows checks`, () => fixture(root => {
  const proposed = commitChanges(root, { 'README.md': '# docs\n' })
  const [steps] = plannedChecks(root, 'pre-push', `refs/heads/topic ${proposed} refs/heads/topic ${remote}`)
  assert.ok(steps.includes('npm run check:coverage:rust'))
}))

test('an unavailable remote head is scoped from the merge base with origin/main', () => fixture(root => {
  const base = git(root, 'rev-parse', 'HEAD')
  git(root, 'update-ref', 'refs/remotes/origin/main', base)
  const proposed = commitChanges(root, { 'README.md': '# docs\n' })
  const [steps] = plannedChecks(root, 'pre-push', `refs/heads/topic ${proposed} refs/heads/topic ${oid}`)
  assert.ok(steps.includes('npm run check:docs'))
  assert.equal(steps.some(step => step.startsWith('cargo ')), false, steps.join())
  assert.deepEqual(changedPaths(root, { update: { revision: proposed, remotes: new Set([oid]), branches: true } }), { paths: ['README.md'], reason: 'remote head unavailable: merge base with origin/main' })
  // Rust work since main is still in that diff, so it still runs.
  const rust = commitChanges(root, { 'src/lib.rs': 'pub fn later() {}\n' })
  const [later] = plannedChecks(root, 'pre-push', `refs/heads/topic ${rust} refs/heads/topic ${oid}`)
  assert.ok(later.includes('npm run check:coverage:rust'))
}))

test('non-branch destinations retain full checks even for docs-only changes', () => fixture(root => {
  const before = git(root, 'rev-parse', 'HEAD')
  const proposed = commitChanges(root, { 'README.md': '# docs\n' })
  const [steps] = plannedChecks(root, 'pre-push', `refs/tags/v1 ${proposed} refs/tags/v1 ${before}`)
  assert.ok(steps.includes('npm run check:coverage:rust'))
}))

test('same proposed commit unions distinct remote baselines once and ignores staged changes', () => fixture(root => {
  const base = git(root, 'rev-parse', 'HEAD')
  const remote = commitChanges(root, { 'src/lib.rs': 'pub fn earlier() {}\n' })
  const proposed = commitChanges(root, { 'README.md': '# docs\n' })
  writeFileSync(join(root, 'source.txt'), 'unrelated staged change\n')
  git(root, 'add', 'source.txt')
  const [steps] = plannedChecks(root, 'pre-push', `refs/heads/topic ${proposed} refs/heads/a ${remote}\nrefs/heads/topic ${proposed} refs/heads/b ${base}`)
  assert.ok(steps.includes('npm run check:coverage:rust'))
  assert.equal(plannedChecks(root, 'pre-push', `refs/heads/topic ${proposed} refs/heads/a ${remote}\nrefs/heads/topic ${proposed} refs/heads/b ${remote}`).length, 1)
}))

for (const rename of [false, true]) test(`push scope retains removed Rust ${rename ? 'rename source' : 'file'}`, () => fixture(root => {
  const remote = commitChanges(root, { 'src/old.rs': 'pub fn old() {}\n' })
  if (rename) git(root, 'mv', 'src/old.rs', 'README.md')
  else git(root, 'rm', 'src/old.rs')
  git(root, '-c', 'core.hooksPath=/dev/null', 'commit', '--quiet', '-m', 'remove Rust')
  const proposed = git(root, 'rev-parse', 'HEAD')
  const [steps] = plannedChecks(root, 'pre-push', `refs/heads/topic ${proposed} refs/heads/topic ${remote}`)
  assert.ok(steps.includes('npm run check:coverage:rust'))
}))

test('the shell hook forwards every remote baseline to a shared proposed driver', () => fixture(root => {
  const before = git(root, 'rev-parse', 'HEAD')
  const driver = "import { readFileSync } from 'node:fs'; console.error('REFS=' + readFileSync(0, 'utf8').trim().split('\\n').length)\n"
  const proposed = commitChanges(root, { 'scripts/dev/verify.mjs': driver })
  const input = `refs/heads/topic ${proposed} refs/heads/a ${before}\nrefs/heads/topic ${proposed} refs/heads/b ${zero}\n`
  const run = spawnSync('sh', [resolve('.githooks/pre-push')], { cwd: root, input, encoding: 'utf8' })
  assert.equal(run.status, 0, run.stderr)
  assert.equal(run.stderr.trim(), 'REFS=2')
}))

test('docs-only shell hooks execute static subprocesses, never Cargo, and propagate a selected failure', () => fixture(root => {
  const before = commitChanges(root, {
    'scripts/dev/verify.mjs': readFileSync(resolve('scripts/dev/verify.mjs'), 'utf8'),
    'scripts/check/check-docstrings.mjs': 'process.exit(0)\n',
    'README.md': '# Before\n',
  })
  git(root, 'update-ref', 'refs/remotes/origin/main', before)
  writeFileSync(join(root, 'README.md'), '# After\n')
  git(root, 'add', 'README.md')
  withGitleaks(0, env => {
    const bin = env.PATH.split(delimiter)[0]
    const log = join(root, 'commands.log')
    writeFileSync(join(bin, 'npm'), '#!/bin/sh\nprintf "%s\\n" "$*" >> "$CHECK_LOG"\nif [ "$2" = check:docs ] && [ "${FAIL_DOCS:-0}" = 1 ]; then exit 7; fi\n', { mode: 0o755 })
    writeFileSync(join(bin, 'cargo'), '#!/bin/sh\necho forbidden-cargo >> "$CHECK_LOG"\nexit 99\n', { mode: 0o755 })
    env = { ...env, CHECK_LOG: log }
    const commit = spawnSync('sh', [resolve('.githooks/pre-commit')], { cwd: root, env, encoding: 'utf8' })
    assert.equal(commit.status, 0, commit.stderr)
    const proposed = commitChanges(root, { 'README.md': '# After\n' })
    const input = `refs/heads/topic ${proposed} refs/heads/topic ${before}\n`
    const push = spawnSync('sh', [resolve('.githooks/pre-push')], { cwd: root, env, input, encoding: 'utf8' })
    assert.equal(push.status, 0, push.stderr)
    const expected = ['check:action-pins', 'check:release-workflow', 'check:versions', 'check:docs', 'check:names', 'skills:check'].map(gate => 'run ' + gate)
    assert.deepEqual(readFileSync(log, 'utf8').trim().split('\n'), [...expected, ...expected])
    const failed = spawnSync('sh', [resolve('.githooks/pre-push')], { cwd: root, env: { ...env, FAIL_DOCS: '1' }, input, encoding: 'utf8' })
    assert.notEqual(failed.status, 0)
    assert.match(failed.stderr, /npm run check:docs failed/)
    assert.doesNotMatch(readFileSync(log, 'utf8'), /forbidden-cargo/)
  })
}))

test('a failed ref-grouping command cannot become an empty successful push check', () => fixture(root => {
  const before = git(root, 'rev-parse', 'HEAD')
  const proposed = commitChanges(root, { 'scripts/dev/verify.mjs': "console.error('driver should not run')\n" })
  withGitleaks(0, env => {
    writeFileSync(join(env.PATH.split(delimiter)[0], 'awk'), '#!/bin/sh\nexit 42\n', { mode: 0o755 })
    const input = `refs/heads/topic ${proposed} refs/heads/topic ${before}\n`
    const run = spawnSync('sh', [resolve('.githooks/pre-push')], { cwd: root, env, input, encoding: 'utf8' })
    assert.notEqual(run.status, 0)
    assert.doesNotMatch(run.stderr, /driver should not run/)
  })
}))

/** The quick lane's commands for `paths`, as command lines. */
const LAYOUT = {
  bin: ['src/main.rs', 'src/stdout.rs', 'src/stdout/', 'src/cli/tests/imported_delivery.rs', 'src/cli/tests/'],
  lib: [{ module: 'cli', paths: ['src/cli.rs', 'src/cli/'] }, { module: 'lang', paths: ['src/lang.rs', 'src/lang/'] }, { module: 'model', paths: ['src/model.rs', 'src/model/'] }, { module: 'rules', paths: ['src/rules.rs', 'src/rules/'] }, { module: 'testing', paths: ['src/testing.rs', 'src/testing/'] }],
  testTargets: ['cli_ux', 'sarif_paths', 'next_modes'],
}
const quick = (paths, diff = '') => quickCommands(paths, diff, 'scope.diff', LAYOUT).map(step => step.join(' '))
const MANIFEST_SCRIPTS = JSON.parse(readFileSync(new URL('../../package.json', import.meta.url), 'utf8')).scripts

/**
 * Every command a quick step reaches, expanding `npm run` and `npm test` chains, so a slow gate
 * nested in a selected script is seen.
 */
const reached = step => {
  if (step === 'npm test') return [step, ...npmChain('test')]
  const name = /^npm run ([\w:.-]+)$/.exec(step)?.[1]
  return name ? [step, ...npmChain(name, MANIFEST_SCRIPTS)] : [step]
}
// What the push hook runs and the quick lane never does.
const PUSH_ONLY = ['cargo build --release', 'cargo test', 'cargo llvm-cov', 'npm run check:coverage:rust', 'npm run check:corpus', 'npm run check:recall', 'npm run check:oracle', 'npm run verify:titles', 'npm run check:hooks', 'npm run check:behavior-runtime', 'npm run check:parameterization-runtime', 'npm run check:title-properties', 'npm run mutants', 'node scripts/check/check-coverage.mjs --rust', 'node scripts/check/check-collection-oracle.mjs', 'node scripts/check/check-duplicates-corpus.mjs']
const QUICK_INVENTORY = 'node scripts/check/check-coverage.mjs --rust-inventory'
const QUICK_EXCLUSIONS = 'node scripts/dev/cargo-tests.mjs test excluded_files -- the_analyzer_reads_the_owned_fixtures --exact'
const assertQuick = steps => {
  for (const command of steps.flatMap(reached)) {
    if (command === QUICK_INVENTORY) continue
    // Bare coverage commands run Rust coverage too; only their `:js` and `--js` forms may run here.
    const exact = ['npm run check', 'npm run check:coverage', 'node scripts/check/check-coverage.mjs']
    assert.equal(exact.includes(command) || PUSH_ONLY.some(slow => command.startsWith(slow)), false, `${command} in ${steps.join(', ')}`)
  }
}

test('the quick lane never reaches a push-only gate, for any scope, through any npm chain', () => {
  const shapes = [[], ['README.md'], ['.github/workflows/ci.yml'], ['action.yml'], ['npm/a.mjs'], ['scripts/dev/a.mjs'], ['scripts/check/a.mjs'], ['fixtures/a.test.ts'], ['package.json'], ['src/model.rs'], ['src/main.rs'], ['tests/cli_ux.rs'], ['tests/support/mod.rs'], ['Cargo.lock'], ['.cargo/config.toml'], null]
  for (const paths of shapes) assertQuick(quick(paths, '+#[cfg(windows)]\n'))
  // The chain expansion itself is live: `check:coverage:js` reaches the coverage script it names.
  assert.ok(reached('npm run check:coverage:js').includes('node scripts/check/check-coverage.mjs --js'))
})

test('documentation and an empty change run the static checks only', () => {
  for (const paths of [['docs/development.md', 'README.md'], []]) {
    const steps = quick(paths)
    assert.deepEqual(steps, hookCommands('pre-commit', paths, 'scope.diff').map(step => step.join(' ')))
    assert.equal(steps.some(step => step.startsWith('cargo') || step.includes('test') || step.includes('duplication')), false, steps.join())
  }
})

test('quick checks follow fixture inputs and reuse the normal integration binary', () => {
  const build = 'cargo build --locked'
  const recall = 'node scripts/check/check-recall.mjs '
  for (const [paths, expectsInventory, expectsOwned, expectsRecall, expectsBuild] of [
    [['README.md'], false, false, false, false],
    [['src/rules/suites/scopes.rs'], true, false, false, false],
    [['scripts/check/check-coverage.mjs'], true, false, false, false],
    [['fixtures/oracle/new/case.test.ts'], false, true, false, false],
    [['tests/fixtures/owned-exclusions.json'], false, true, false, false],
    [['fixtures/recall/new/nested/config.json'], false, true, true, false],
    [['fixtures/recall/manifest.json'], false, true, true, false],
    [['fixtures/recallish/test.ts'], false, true, false, false],
    [['scripts/check/next-duplicates-known.json'], false, false, true, true],
    [['scripts/check/check-recall.mjs'], false, false, true, true],
    [null, true, true, true, false],
  ]) {
    const steps = quick(paths)
    const scope = JSON.stringify(paths)
    assert.equal(steps.includes(QUICK_INVENTORY), expectsInventory, scope)
    assert.equal(steps.includes(QUICK_EXCLUSIONS), expectsOwned, scope)
    assert.equal(steps.includes(build), expectsBuild, scope)
    const recallStep = steps.find(step => step.startsWith(recall))
    assert.equal(Boolean(recallStep), expectsRecall, scope)
    if (recallStep) {
      assert.equal(recallStep, `${recall}${join('target', 'debug', process.platform === 'win32' ? 'vitest-dedup.exe' : 'vitest-dedup')}`)
      assert.ok(steps.indexOf(expectsOwned ? QUICK_EXCLUSIONS : build) < steps.indexOf(recallStep))
    }
  }
  const withFullTarget = quickCommands(['fixtures/recall/new/case.test.ts', 'tests/excluded_files.rs'], '', undefined, {
    ...LAYOUT, testTargets: [...LAYOUT.testTargets, 'excluded_files'],
  }).map(step => step.join(' '))
  assert.ok(withFullTarget.includes('node scripts/dev/cargo-tests.mjs test excluded_files'))
  assert.ok(!withFullTarget.includes(QUICK_EXCLUSIONS) && !withFullTarget.includes(build))
})

test('a library module runs format, lints, rustdoc, duplication and its own unit tests', () => {
  const steps = quick(['src/lang/js_text.rs', 'src/rules.rs'])
  // Cheapest first: format and duplication precede the first compile.
  assert.deepEqual(steps.slice(-5), [
    'cargo fmt --all --check',
    'npm run check:duplication',
    'cargo clippy --all-targets --all-features --locked',
    'cargo doc --no-deps --document-private-items --locked',
    'node scripts/dev/cargo-tests.mjs lib lang rules',
  ])
  assert.equal(steps.some(step => step.includes('x86_64-pc-windows-gnu') || step.endsWith(' bin') || step.includes('cargo-tests.mjs test') || step.includes('coverage:')), false, steps.join())
  // JavaScript coverage follows the push hook: none for a workflow, and the manifests' `npm run check` holds it.
  assert.equal(quick(['.github/workflows/ci.yml']).includes('npm run check:coverage:js'), false)
  for (const path of ['package.json', 'package-lock.json']) assert.ok(quick([path]).includes('npm run check:coverage:js'), path)
  assert.ok(npmChain('check').includes('npm run check:coverage:js'), 'the manifests run coverage through the check chain')
  for (const paths of [['README.md'], ['src/model.rs'], ['scripts/dev/a.mjs'], ['action.yml'], ['npm/a.mjs'], ['fixtures/a.test.ts'], ['package.json'], ['.github/workflows/ci.yml'], null]) {
    const push = prePush(paths)
    assert.equal(quick(paths).includes('npm run check:coverage:js'), push.includes('npm run check:coverage:js') || push.includes('npm run check'), JSON.stringify(paths))
  }
})

test('the binary, the shared roots and integration targets select their own tests', () => {
  assert.deepEqual(quickRustTests(['src/main.rs'], LAYOUT), [['node', 'scripts/dev/cargo-tests.mjs', 'bin']])
  assert.deepEqual(quickRustTests(['src/stdout.rs'], LAYOUT), [['node', 'scripts/dev/cargo-tests.mjs', 'bin']])
  // A `#[path]` module of the binary inside a library module's directory, or one of its child
  // files, may belong to either root, so both run.
  for (const path of ['src/cli/tests/imported_delivery.rs', 'src/cli/tests/cases.rs']) assert.deepEqual(quickRustTests([path], LAYOUT), [['node', 'scripts/dev/cargo-tests.mjs', 'lib', 'cli'], ['node', 'scripts/dev/cargo-tests.mjs', 'bin']], path)
  assert.deepEqual(quickRustTests(['src/cli/parse.rs'], LAYOUT), [['node', 'scripts/dev/cargo-tests.mjs', 'lib', 'cli']])
  // Two `#[path]` modules sharing a directory both run for a file in it.
  const shared = { bin: [], lib: rootModules('#[path = "shared/a.rs"] mod a;\n#[path = "shared/b.rs"] mod b;\n'), testTargets: [] }
  assert.deepEqual(quickRustTests(['src/shared/b.rs'], shared), [['node', 'scripts/dev/cargo-tests.mjs', 'lib', 'a', 'b']])
  // A source file neither root declares runs the library suite rather than a guessed filter.
  assert.deepEqual(quickRustTests(['src/undeclared.rs'], LAYOUT), [['node', 'scripts/dev/cargo-tests.mjs', 'lib']])
  for (const path of ['src/lib.rs', 'src/testing.rs', 'Cargo.toml', 'Cargo.lock']) assert.deepEqual(quickRustTests([path, 'src/rules.rs'], LAYOUT), [['node', 'scripts/dev/cargo-tests.mjs', 'lib']], path)
  assert.deepEqual(quickRustTests(['tests/cli_ux.rs', 'tests/next_modes/case.rs'], LAYOUT), [['node', 'scripts/dev/cargo-tests.mjs', 'test', 'cli_ux', 'next_modes']])
  for (const path of ['tests/support/mod.rs', 'tests/fixtures/config-globs/vitest.config.ts']) assert.deepEqual(quickRustTests([path], LAYOUT), [['node', 'scripts/dev/cargo-tests.mjs', 'test', 'cli_ux', 'next_modes', 'sarif_paths']], path)
  assert.deepEqual(quickRustTests(['src/model.rs', 'src/main.rs', 'tests/cli_ux.rs'], LAYOUT).map(step => step.slice(2).join(' ')), ['lib model', 'bin', 'test cli_ux'])
  assert.deepEqual(quickRustTests(null, LAYOUT), [['node', 'scripts/dev/cargo-tests.mjs', 'lib']])
  // An unknown path beside known ones widens the library and keeps the binary and targets.
  assert.deepEqual(quick(['src/main.rs', 'tests/cli_ux.rs', '.gitignore']).filter(step => step.includes('cargo-tests')), ['node scripts/dev/cargo-tests.mjs lib', 'node scripts/dev/cargo-tests.mjs bin', 'node scripts/dev/cargo-tests.mjs test cli_ux', QUICK_EXCLUSIONS])
  assert.deepEqual(quickRustTests(['examples/depth.rs', 'README.md'], LAYOUT), [])
})

test('the crate layout is read from this checkout', () => {
  const layout = crateLayout(resolve('.'))
  for (const path of ['src/main.rs', 'src/diagnostics.rs', 'src/rss.rs', 'src/stdout.rs', 'src/memory_roof_tests.rs']) assert.ok(layout.bin.includes(path), path)
  assert.equal(layout.bin.includes('src/tests.rs'), false, 'an inline module has no file to change')
  for (const module of ['cli', 'lang', 'rules', 'testing', 'confine']) assert.ok(layout.lib.some(entry => entry.module === module), module)
  for (const target of ['cli_process', 'cli_ux', 'docs_contract', 'imported_delivery', 'next_modes']) assert.ok(layout.testTargets.includes(target), target)
  assert.deepEqual(quickRustTests(['tests/cli_process.rs', 'tests/imported_delivery.rs'], layout), [['node', 'scripts/dev/cargo-tests.mjs', 'test', 'cli_process', 'imported_delivery']])
  for (const path of ['src/main.rs', 'src/stdout.rs']) {
    assert.deepEqual(quickRustTests([path], layout), [
      ['node', 'scripts/dev/cargo-tests.mjs', 'bin'],
      ['node', 'scripts/dev/cargo-tests.mjs', 'test', 'cli_process', 'imported_delivery'],
    ], path)
  }
  assert.equal(layout.testTargets.includes('support'), false)
})

test('a test directory with main.rs is an integration target; a helper directory is not', () => fixture(root => {
  for (const [path, text] of [['tests/flat.rs', ''], ['tests/nested/main.rs', 'mod part;\n'], ['tests/nested/part.rs', ''], ['tests/support/mod.rs', '']]) {
    mkdirSync(dirname(join(root, path)), { recursive: true })
    writeFileSync(join(root, path), text)
  }
  const layout = crateLayout(root)
  assert.deepEqual(layout.testTargets.sort(), ['flat', 'nested'])
  assert.deepEqual(quickRustTests(['tests/nested/part.rs'], layout), [['node', 'scripts/dev/cargo-tests.mjs', 'test', 'nested']])
}))

test('a crate root owns its declared files, honouring #[path] through other attributes', () => {
  assert.deepEqual(rootModules('pub mod cli;\n#[cfg(test)]\n#[path = "cli/tests/x.rs"]\nmod x_tests;\nmod tests {\n}\npub(crate) mod testing;\n'), [
    { module: 'cli', paths: ['src/cli.rs', 'src/cli/'] },
    { module: 'x_tests', paths: ['src/cli/tests/x.rs', 'src/cli/tests/'] },
    { module: 'testing', paths: ['src/testing.rs', 'src/testing/'] },
  ])
  // A `#[path]` separated from its declaration by code applies to nothing.
  assert.deepEqual(rootModules('#[path = "a/b.rs"]\nfn f() {}\nmod c;\n'), [{ module: 'c', paths: ['src/c.rs', 'src/c/'] }])
  // Comments and blank lines are whitespace, and an attribute may share the declaration's line.
  const commented = rootModules('#[path = "cli/tests/x.rs"]\n// Binary-only tests.\n\n/* kept */ /// doc\nmod x_tests;\n#[cfg(test)] #[path = "y.rs"] mod y; // mod z;\nmod tests_inline {}\n')
  assert.deepEqual(commented, [{ module: 'x_tests', paths: ['src/cli/tests/x.rs', 'src/cli/tests/'] }, { module: 'y', paths: ['src/y.rs', 'src/'] }])
  const layout = { bin: ['src/main.rs', ...commented.flatMap(entry => entry.paths)], lib: [{ module: 'cli', paths: ['src/cli.rs', 'src/cli/'] }], testTargets: [] }
  for (const path of ['src/cli/tests/x.rs', 'src/cli/tests/x/child.rs', 'src/cli/tests/sibling.rs']) assert.ok(quickRustTests([path], layout).some(step => step.join(' ') === 'node scripts/dev/cargo-tests.mjs bin'), path)
  // A `#[path]` value names the file Git reports, whatever its spelling.
  for (const spelling of ['./cli/tests/x.rs', 'cli/./tests/../tests/x.rs', 'cli\\\\tests\\\\x.rs']) {
    assert.deepEqual(rootModules(`#[path = "${spelling}"]\nmod x_tests;\n`), [{ module: 'x_tests', paths: ['src/cli/tests/x.rs', 'src/cli/tests/'] }], spelling)
  }
})

test('the Windows cross-check follows changed Rust lines that name cfg, filesystem calls or paths', () => {
  const rustDiff = line => `diff --git a/src/a.rs b/src/a.rs\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1 +1 @@\n${line}\n`
  for (const line of ['+#[cfg(windows)]', '+#[cfg_attr(windows, path = "windows.rs")]', '-    std::fs::write(path, bytes)?;', '+fn read(path: &Path) {}', '+let p = PathBuf::new();', '+    path.canonicalize()', '+use std::os::unix::fs::symlink;', '+const S: char = std::path::MAIN_SEPARATOR;']) {
    assert.equal(windowsSensitive(['src/a.rs'], rustDiff(line)), true, line)
  }
  for (const line of ['+let total = count + 1;', ' #[cfg(windows)]']) assert.equal(windowsSensitive(['src/a.rs'], rustDiff(line)), false, line)
  // The `---`/`+++` headers name the file, which is not a changed line, even when the name would match.
  assert.equal(windowsSensitive(['src/Path.rs'], 'diff --git a/src/Path.rs b/src/Path.rs\n--- a/src/Path.rs\n+++ b/src/Path.rs\n+let n = 1;\n'), false)
  // Only Rust lines count; a Cargo manifest or an unknown scope always does.
  assert.equal(windowsSensitive(['docs/a.md'], 'diff --git a/docs/a.md b/docs/a.md\n+std::fs::write and cfg\n'), false)
  assert.equal(windowsSensitive(['Cargo.toml'], ''), true)
  assert.equal(windowsSensitive(null, ''), true)
  assert.ok(quick(['src/a.rs'], rustDiff('+#[cfg(windows)]')).includes('cargo check --all-targets --all-features --locked --target x86_64-pc-windows-gnu'))
})

const windowsCheck = 'cargo check --all-targets --all-features --locked --target x86_64-pc-windows-gnu'

/** Include the same scanner modules that the real push exports from its proposed commit. */
function windowsFixture(body) {
  return fixture(root => {
    const modules = ['scripts/dev/windows-context.mjs', 'scripts/check/lib/rust-test-modules.mjs']
    commitChanges(root, Object.fromEntries(modules.map(path => [path, readFileSync(resolve(path), 'utf8')])))
    return body(root)
  })
}

const conditionalGuards = ['', 'r#'].flatMap(prefix => [
  [`${prefix}cfg attribute`, `#[${prefix}cfg(windows)]\n`, 1],
  [`${prefix}cfg_attr attribute`, `#[${prefix}cfg_attr(not(windows), cfg(any()))]\n`, 1],
  [`${prefix}cfg with plain test predicate`, `#[${prefix}cfg(${prefix}test)]\n`, 0],
  ...[['(', ')'], ['[', ']'], ['{', '}']].flatMap(([open, close]) => [
    [`${prefix}cfg macro ${open}windows${close}`, `const HOST: bool = ${prefix}cfg!${open}windows${close};\n`, 1],
    [`${prefix}cfg macro ${open}test${close}`, `const IN_TESTS: bool = ${prefix}cfg!${open}${prefix}test${close};\n`, 0],
    [`${prefix}cfg_select macro ${open}windows${close}`, `const SIZE: u32 = ${prefix}cfg_select!${open}windows => 1, _ => 0${close};\n`, 1],
  ]),
])

const rustWhitespace = '\n\t\v\f\r \u0085\u200e\u200f\u2028\u2029'

for (const [name, guard, expected] of [
  ['nested multiline Windows', '#[cfg(\n    all(not(target_arch = "aarch64"), windows)\n)]\n', 1],
  ['commented Windows', '#[cfg /* platform */ (windows)]\n', 1],
  ['Windows after a longer raw literal', 'const RAW: &str = r###########"ends in backslash\\"###########;\n#[cfg(windows)]\n', 1],
  ['literal mentioning Windows', 'const EXAMPLE: &str = "#[cfg(windows)]";\n', 0],
  ['test-only', '#[cfg(not(test))]\n', 0],
  ['ordinary', '', 0],
  ['Rust whitespace in a Windows attribute', `#[cfg${rustWhitespace}(windows)]\n`, 1],
  ['Rust whitespace in a test-only attribute', `#[cfg${rustWhitespace}(test)]\n`, 0],
  ['a Unicode macro name ending in cfg', 'const CHECK: bool = Ωcfg!(windows);\n', 0],
  ['an astral character before the guard', `const CHARS: [char; 2] = ['🦀','"'];\n#[cfg(windows)]\n`, 1],
  ['a Unicode escape before the guard', String.raw`const CHARS: [char; 2] = ['\u{1_F___980}','"'];` + '\n#[cfg(windows)]\n', 1],
  ['a quoted shebang before the guard', '#!/usr/bin/env rust-script "\n#[cfg(windows)]\n', 1],
  ['an inner Windows attribute after comment trivia', '#! /* preamble */ [cfg(windows)]\n', 1],
  ['an inner test-only attribute after comment trivia', '#! /* preamble */ [cfg(test)]\n', 0],
  ...conditionalGuards,
]) test(`a body-only edit with ${name} selects the expected Windows checks`, () => windowsFixture(root => {
  const path = 'src/memory.rs'
  const body = value => `${guard}fn get_size() -> u32 {\n    let size = ${value};\n    size\n}\n`
  const base = commitChanges(root, { [path]: body(1) })
  git(root, 'update-ref', 'refs/remotes/origin/main', base)
  writeFileSync(join(root, path), body(2))
  const [quickPlan] = plannedChecks(root, 'quick')
  const head = commitChanges(root, { [path]: body(2) })
  const push = `refs/heads/topic ${head} refs/heads/topic ${'0'.repeat(head.length)}\n`
  const [pushPlan] = plannedChecks(root, 'pre-push', push, base)
  const binary = join('target', 'debug', process.platform === 'win32' ? 'vitest-dedup.exe' : 'vitest-dedup')
  assert.ok(pushPlan.includes(`node scripts/check/check-recall.mjs ${binary}`))
  assert.deepEqual([quickPlan, pushPlan].map(plan => plan.filter(step => step === windowsCheck).length), [expected, expected])
}))

test('focused push finds a Windows body edit only in the outgoing range', () => windowsFixture(root => {
  const path = 'src/memory.rs'
  const source = value => `#[cfg(windows)]\nfn memory() -> u32 {\n    ${value}\n}\n`
  const base = commitChanges(root, { [path]: source(1), 'src/plain.rs': 'fn plain() {}\n' })
  git(root, 'update-ref', 'refs/remotes/origin/main', base)
  const remote = commitChanges(root, { [path]: source(2) })
  const proposed = commitChanges(root, { [path]: source(1), 'src/plain.rs': 'fn changed() {}\n' })
  writeFileSync(join(root, path), 'fn memory() -> u32 { 3 }\n')
  writeFileSync(join(root, 'scripts/dev/windows-context.mjs'), 'process.stdout.write("clear")\n')
  const [newBranch] = plannedChecks(root, 'pre-push', `refs/heads/topic ${proposed} refs/heads/topic ${'0'.repeat(proposed.length)}\n`, base)
  const [incremental] = plannedChecks(root, 'pre-push', `refs/heads/topic ${proposed} refs/heads/topic ${remote}\n`, base)
  assert.deepEqual([newBranch, incremental].map(plan => plan.filter(step => step === windowsCheck).length), [0, 1])
}))

test('quick runs the Windows cross-check when Git omits Rust source context', () => fixture(root => {
  const path = 'src/memory.rs'
  const base = commitChanges(root, { [path]: 'fn first() {}\n', '.gitattributes': `${path} -diff\n` })
  git(root, 'update-ref', 'refs/remotes/origin/main', base)
  writeFileSync(join(root, path), 'fn second() {}\n')
  const [plan] = plannedChecks(root, 'quick')
  assert.equal(plan.filter(step => step === windowsCheck).length, 1)
}))

test('blank lines at the Rust context cutoff cannot hide a late Windows guard', () => fixture(root => {
  const path = 'src/memory.rs'
  const source = value => `fn helper() -> u32 { ${value} }${'\n'.repeat(100_002)}#[cfg(windows)]\nfn windows() -> u32 { helper() }\n`
  const base = commitChanges(root, { [path]: source(1) })
  git(root, 'update-ref', 'refs/remotes/origin/main', base)
  writeFileSync(join(root, path), source(2))
  const [plan] = plannedChecks(root, 'quick')
  assert.equal(plan.filter(step => step === windowsCheck).length, 1)
}))

test('the Windows selector uses the same context regardless of caller Git diff settings', () => fixture(root => {
  const path = 'src/memory.rs'
  const plain = 'src/plain.rs'
  const source = value => `fn helper() -> u32 {\n    ${value}\n}\n\n#[cfg(windows)]\nfn memory() -> u32 { helper() }\n`
  const base = commitChanges(root, { [path]: source(1), [plain]: 'fn first() {}\n' })
  git(root, 'update-ref', 'refs/remotes/origin/main', base)
  writeFileSync(join(root, path), source(2))
  const settings = [
    { GIT_DIFF_OPTS: '--unified=1' },
    { GIT_LITERAL_PATHSPECS: '1' },
    { GIT_GLOB_PATHSPECS: '1' },
  ]
  const crossChecks = () => settings.map(env => {
    const [plan] = plannedChecks(root, 'quick', undefined, undefined, env)
    return plan.filter(step => step === windowsCheck).length
  })
  assert.deepEqual(crossChecks(), [1, 1, 1])
  writeFileSync(join(root, path), source(1))
  writeFileSync(join(root, plain), 'fn second() {}\n')
  assert.deepEqual(crossChecks(), [0, 0, 0])
}))

test('an unknown path runs every quick check, and still no push-only gate', () => {
  const steps = quick(['.cargo/config.toml'])
  for (const step of ['cargo fmt --all --check', 'npm run test:action', 'npm test', 'npm run pack:check', 'npm run test:dev-checks', 'npm run test:check-lib', 'npm run check:duplication', 'npm run check:coverage:js', 'cargo clippy --all-targets --all-features --locked', 'cargo doc --no-deps --document-private-items --locked', 'cargo check --all-targets --all-features --locked --target x86_64-pc-windows-gnu', 'node scripts/dev/cargo-tests.mjs lib']) assert.ok(steps.includes(step), step)
  assert.deepEqual(steps, quick(null))
  assert.equal(new Set(steps).size, steps.length)
})

test('a script change runs its suites, duplication and JavaScript coverage, and compiles nothing', () => {
  for (const [path, suite] of [['scripts/dev/a.mjs', 'npm run test:dev-checks'], ['scripts/check/a.mjs', 'npm run test:check-lib'], ['action.yml', 'npm run test:action'], ['npm/a.mjs', 'npm run pack:check']]) {
    const steps = quick([path])
    assert.ok(steps.includes(suite) && steps.includes('npm run check:duplication') && steps.includes('npm run check:coverage:js'), steps.join())
    assert.equal(steps.some(step => step.startsWith('cargo') || step.includes('cargo-tests')), false, steps.join())
  }
})

test('the quick scope is the working tree against main, untracked files included', () => fixture(root => {
  git(root, 'update-ref', 'refs/remotes/origin/main', git(root, 'rev-parse', 'HEAD'))
  commitChanges(root, { 'README.md': '# Documentation\n' })
  commitChanges(root, { '.gitignore': 'ignored.rs\n/target\n', 'src/lib.rs': 'pub mod new;\n' })
  writeFileSync(join(root, 'README.md'), '# Edited, not staged\n')
  writeFileSync(join(root, 'src', 'new.rs'), '#[cfg(windows)]\npub fn added() {}\n')
  writeFileSync(join(root, 'ignored.rs'), 'fn ignored() {}\n')
  const change = quickChange(root)
  assert.deepEqual(change.paths.sort(), ['.gitignore', 'README.md', 'src/lib.rs', 'src/new.rs'])
  assert.match(change.diff, /\+#\[cfg\(windows\)\]/)
  assert.match(change.diff, /\+# Edited, not staged/)
  assert.doesNotMatch(change.diff, /fn ignored/)
  assert.equal(windowsSensitive(change.paths, change.diff), true)
  // `.gitignore` is an unknown path, so the planned run is every quick check.
  const [unknown] = plannedChecks(root, 'quick')
  assert.ok(unknown.includes('node scripts/dev/cargo-tests.mjs lib'), unknown.join())
  git(root, 'update-ref', 'refs/remotes/origin/main', git(root, 'rev-parse', 'HEAD'))
  const [steps] = plannedChecks(root, 'quick')
  assert.ok(steps.includes('node scripts/dev/cargo-tests.mjs lib new'), steps.join())
  assert.ok(steps.includes('cargo check --all-targets --all-features --locked --target x86_64-pc-windows-gnu'), steps.join())
  assert.equal(steps.some(step => step.includes('test:')), false, steps.join())
  git(root, 'update-ref', '-d', 'refs/remotes/origin/main')
  assert.equal(quickChange(root).paths, null)
  // Untracked files alone still form a diff that starts at a file header.
  git(root, 'update-ref', 'refs/remotes/origin/main', git(root, 'rev-parse', 'HEAD'))
  git(root, 'checkout', '--quiet', '--', 'README.md')
  const untracked = quickChange(root)
  assert.deepEqual(untracked.paths, ['src/new.rs'])
  assert.match(untracked.diff, /^diff --git /)
  const docs = join(root, 'untracked.diff')
  writeFileSync(docs, untracked.diff)
  const checked = spawnSync(process.execPath, [resolve('scripts/check/check-docstrings.mjs'), '--diff-file', docs], { cwd: root, encoding: 'utf8' })
  assert.doesNotMatch(checked.stderr, /Malformed/, checked.stderr)
}))

for (const noPrefix of [false, true]) {
  test(`quick checks route untracked Rust with diff.noprefix=${noPrefix}`, () => fixture(root => {
    git(root, 'update-ref', 'refs/remotes/origin/main', git(root, 'rev-parse', 'HEAD'))
    git(root, 'config', 'diff.noprefix', String(noPrefix))
    mkdirSync(join(root, 'src'))
    mkdirSync(join(root, 'docs'))
    writeFileSync(join(root, 'docs', 'guard.md'), '#[cfg(windows)]\n')
    const rust = join(root, 'src', 'Path.rs')
    writeFileSync(rust, 'pub fn count() -> usize { 1 }\n')
    const [ordinary] = plannedChecks(root, 'quick')
    assert.equal(ordinary.includes(windowsCheck), false)

    writeFileSync(rust, '#[cfg(windows)]\npub fn count() -> usize { 1 }\n')
    const [guarded] = plannedChecks(root, 'quick')
    assert.equal(guarded.filter(step => step === windowsCheck).length, 1)
  }))
}
