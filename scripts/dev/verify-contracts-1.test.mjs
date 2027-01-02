import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'

import { existsSync, mkdirSync, mkdtempSync, realpathSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs"
import { tmpdir } from 'node:os'
import { dirname, join } from "node:path"
import { test } from 'node:test'
import { LANES, cleanEnvironment, laneShare, main, pruneLogs, repositoryKey, runSteps, withLock } from "./verify.mjs"

import { zero, git, fixture } from "../../npm/test/support/verify.mjs"
import { gitEnvironment } from '../../npm/test/support/git.mjs'

/** Exercise the real installer without letting its process-global Git context select a neighbour. */
function installFixtureHooks(root) {
  const owner = new URL('./verify.mjs', import.meta.url).href
  const source = `import { installHooks } from ${JSON.stringify(owner)}; process.stdout.write(installHooks(process.argv[1]));`
  return execFileSync(process.execPath, ['--input-type=module', '-e', source, root], {
    cwd: root, env: gitEnvironment(), encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'],
  }).trim()
}

test('a second push gets its own export and cache, and a manual run never takes lane 1', () => fixture(root => {
  const common = join(root, '.git')
  const env = gitEnvironment()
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
  main(['pre-commit'], { root, env: gitEnvironment(), print() {}, check(snapshot, steps) {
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
    main(['pre-commit'], { root, env: { ...gitEnvironment(), XDG_RUNTIME_DIR: runtime }, print() {}, check(source) {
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
  main(['pre-push'], { root, input, check, print() {}, env: { ...gitEnvironment(), CARGO_BUILD_JOBS: '', RUST_TEST_THREADS: '' } })
  main(['pre-push'], { root, input, check, print() {}, env: { ...gitEnvironment(), CARGO_BUILD_JOBS: '7', RUST_TEST_THREADS: '5' } })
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
  assert.throws(() => installFixtureHooks(root), /Missing hook/)
  mkdirSync(join(root, '.githooks'))
  for (const name of ['pre-commit', 'pre-push']) writeFileSync(join(root, '.githooks', name), '#!/bin/sh\n')
  git(root, 'config', 'core.hooksPath', '/someone-else/hooks')
  assert.throws(() => installFixtureHooks(root), /preserved/)
  assert.equal(git(root, 'config', '--get', 'core.hooksPath'), '/someone-else/hooks')
  git(root, 'config', '--unset', 'core.hooksPath')
  const hookPath = installFixtureHooks(root)
  assert.equal(git(root, 'config', '--worktree', '--get', 'core.hooksPath'), hookPath)
  assert.equal(git(root, 'config', '--local', '--get', 'extensions.worktreeConfig'), 'true')
  assert.equal(installFixtureHooks(root), hookPath)
}))

test('pre-commit checks staged Rust, pre-push checks the specified commit, and deletion skips', () => fixture(root => {
  const output = []; const snapshots = []
  const env = gitEnvironment()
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
  const env = { ...gitEnvironment(), CARGO_TARGET_DIR: 'cache', CARGO_LLVM_COV_TARGET_DIR: 'coverage', CARGO_BUILD_BUILD_DIR: shared, CARGO_LLVM_COV_BUILD_DIR: shared }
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
