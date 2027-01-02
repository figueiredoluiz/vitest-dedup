import assert from 'node:assert/strict'
import { execFileSync, spawnSync } from 'node:child_process'
import { chmodSync, existsSync, lstatSync, mkdirSync, realpathSync, readFileSync, rmSync, writeFileSync } from "node:fs"

import { basename, dirname, join, sep } from "node:path"
import { test } from 'node:test'
import { main, repositoryKey, withNodeModules, withTargetCache } from "./verify.mjs"

import { zero, git, fixture, stageLink, withGitleaks, repoPath } from "../../npm/test/support/verify.mjs"
import { gitEnvironment } from '../../npm/test/support/git.mjs'

test('one repository exports every hook snapshot to one cleared directory and one cache; another repository gets its own', () => fixture(root => fixture(other => {
  const seen = []; const caches = []
  const run = (where) => main(['pre-push'], { root: where, input: `ref ${git(where, 'rev-parse', 'HEAD')} remote ${zero}`, env: { ...gitEnvironment(), CARGO_TARGET_DIR: join(root, 'external') }, print: () => {}, check: (snapshot, _steps, options) => {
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

test('hook exports prefer the private runtime directory and fail clearly when the fixed directory is not ours', { skip: process.platform === 'win32' && 'POSIX permissions' }, (t) => fixture(root => {
  const runtime = join(root, 'runtime')
  mkdirSync(runtime)
  const env = { ...gitEnvironment(), XDG_RUNTIME_DIR: runtime }
  const input = `ref ${git(root, 'rev-parse', 'HEAD')} remote ${zero}`
  let snapshot
  main(['pre-push'], { root, env, input, print: () => {}, check: s => { snapshot = s } })
  assert.equal(dirname(dirname(snapshot)), runtime)
  if (typeof process.getuid === 'function' && process.getuid() === 0) { t.skip('root bypasses POSIX directory permissions'); return }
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
  main(['fast'], { root, env: { ...gitEnvironment(), CARGO_TARGET_DIR: 'cache', CARGO_LLVM_COV_TARGET_DIR: 'coverage' }, print: () => {}, check: (cwd, _steps, options) => {
    assert.equal(cwd, root)
    assert.equal(options.env.CARGO_TARGET_DIR, join(root, 'cache'))
    assert.equal(options.env.CARGO_LLVM_COV_TARGET_DIR, join(root, 'coverage'))
  } })
  for (const args of [[], ['nope'], ['fast', 'extra']]) assert.throws(() => main(args, { root, env: gitEnvironment() }), /Usage/)
}))

test('CLI reports invalid usage and exits nonzero', () => {
  const run = spawnSync(process.execPath, [repoPath('scripts/dev/verify.mjs'), 'invalid'], { encoding: 'utf8' })
  assert.equal(run.status, 1)
  assert.match(run.stderr, /Usage/)
})

test('deleting staged Rust still counts as a Rust change', () => fixture(root => {
  writeFileSync(join(root, 'removed.rs'), 'fn main() {}\n')
  git(root, 'add', 'removed.rs')
  git(root, '-c', 'core.hooksPath=/dev/null', 'commit', '--quiet', '-m', 'Rust fixture')
  git(root, 'rm', 'removed.rs')
  main(['pre-commit'], { root, env: gitEnvironment(), print: () => {}, check: (snapshot, steps) => {
    assert.equal(existsSync(join(snapshot, 'removed.rs')), false)
    // The deletion is a Rust change, so commit-time still formats; Clippy belongs to push.
    assert.ok(steps.some(step => step[1] === 'fmt'))
  } })
}))

test('main installer routes to worktree configuration', () => fixture(root => {
  mkdirSync(join(root, '.githooks'))
  for (const name of ['pre-commit', 'pre-push']) writeFileSync(join(root, '.githooks', name), '#!/bin/sh\n')
  const output = execFileSync(process.execPath, [repoPath('scripts/dev/verify.mjs'), 'install'], {
    cwd: root, env: gitEnvironment(), encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'],
  })
  assert.equal(git(root, 'config', '--worktree', '--get', 'core.hooksPath'), join(root, '.githooks'))
  assert.match(output, /Hooks installed/)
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
    stageLink(root, path, 'source.txt')
  }
  main(['pre-commit'], { root, env: gitEnvironment(), print: () => {}, check: (_snapshot, steps) => assert.ok(steps.some(step => step[0] === 'cargo')) })
}))

test('snapshots see the checkout\'s node_modules only when it exists, and the alias never outlives the check', () => fixture(root => {
  // `npm run check` inside a snapshot reaches the title harness, which spawns the pinned Vitest
  // from node_modules; a snapshot of tracked files alone would fail every hook-driven push.
  const env = gitEnvironment()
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
  const env = gitEnvironment()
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
  main(['pre-commit'], { root, env: gitEnvironment(), print: () => {}, check: (_snapshot, steps) => {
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
      const result = spawnSync('sh', [repoPath('.githooks/pre-commit')], { cwd: root, encoding: 'utf8', env })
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
  writeFileSync(join(root, 'scripts/dev/verify.mjs'), readFileSync(repoPath('scripts/dev/verify.mjs')))
  writeFileSync(join(root, 'scripts/check/check-docstrings.mjs'), [
    "import { writeFileSync } from 'node:fs'",
    'writeFileSync(process.env.EXPORT_PATH, process.cwd())',
    "process.kill(process.ppid, 'SIGKILL')",
  ].join('\n'))
  git(root, 'add', 'scripts')
  const hook = repoPath('.githooks/pre-commit')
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
  const hooks = repoPath('.githooks')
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
  const hooks = repoPath('.githooks')
  const run = withGitleaks(1, env => spawnSync('git', ['-c', `core.hooksPath=${hooks}`, 'commit', '-m', 'must reject'], { cwd: root, encoding: 'utf8', env }))
  assert.notEqual(run.status, 0)
  assert.match(run.stderr, /fake gitleaks exit 1/)
  assert.doesNotMatch(run.stderr, /snapshot verifier rejected/)
}))
