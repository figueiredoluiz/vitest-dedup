import assert from 'node:assert/strict'
import { spawnSync } from "node:child_process"
import { mkdirSync, readFileSync, writeFileSync } from "node:fs"

import { join } from "node:path"
import { test } from 'node:test'
import { commands, hookCommands, hookScope, main, runSteps, withTargetCache } from "./verify.mjs"

import { zero, git, fixture, commitChanges, plannedChecks, prePush, SLOW, repoPath } from "../../npm/test/support/verify.mjs"
import { gitEnvironment } from '../../npm/test/support/git.mjs'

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
  const base = ['-c', `core.hooksPath=${repoPath('.githooks')}`, 'push', join(root, 'remote.git')]
  const run = spawnSync('git', [...base, `${revisions[0]}:refs/heads/a`, `${revisions[0]}:refs/heads/b`, `${revisions[1]}:refs/heads/c`], { cwd: root, env: gitEnvironment(), encoding: 'utf8' })
  assert.equal(run.status, 0, run.stderr)
  for (const name of ['first', 'second']) assert.equal(run.stderr.split(`${name} proposed driver`).length - 1, 1, run.stderr)
  const deletion = spawnSync('git', [...base, '--delete', 'a', 'b', 'c'], { cwd: root, env: gitEnvironment(), encoding: 'utf8' })
  assert.equal(deletion.status, 0, deletion.stderr)
  assert.doesNotMatch(deletion.stderr, /proposed driver/)
}))

test('CLI entry runs through a directory alias rather than silently skipping checks', () => fixture(root => {
  const driver = join(root, 'driver')
  mkdirSync(driver)
  writeFileSync(join(driver, 'verify.mjs'), readFileSync(repoPath('scripts/dev/verify.mjs')))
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

/** Build the independent revision graph used by the focused-push route controls. */
function focusedHistory(root) {
  const env = gitEnvironment()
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
  return { env, base, focused, rust, rustFollowup, restoredWindows, fixtureHead, restoredFixture, mixed, rustAfterMixed, manifest, testFixture, newerMain, mergedMain, focusOn }
}

/** Capture each real route plan without invoking its build or corpus commands. */
function focusedRunner(root, base) {
  return (revision, settings, { refs = ['refs/heads/topic'], remote = base } = {}) => {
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
}

/** A dependency-changing fork cannot masquerade as an affected-only source push. */
function assertForkFallback(root, { base, env, run, focused, newBranch, focusOn, debugRecall }) {
  git(root, 'checkout', '--quiet', '--detach', base)
  const forkMain = commitChanges(root, { 'Cargo.lock': '# fork dependency edit\n' })
  git(root, 'update-ref', 'refs/remotes/origin/main', forkMain)
  const forkTopic = commitChanges(root, { 'src/demo.rs': 'pub fn fork_topic() {}\n' })
  assert.deepEqual(run(forkTopic, { ...env, VITEST_DEDUP_HOOK_PROFILE: 'focused' }, newBranch), run(forkTopic, env, newBranch))
  assert.deepEqual(run(forkTopic, focused, newBranch), run(forkTopic, env, newBranch))
  assert.ok(run(forkTopic, focusOn(forkMain), newBranch).includes(debugRecall))
}

test('focused push uses affected tests and debug corpus checks only for the requested Rust or fixture scope', () => fixture(root => {
  const { env, base, focused, rust, rustFollowup, restoredWindows, fixtureHead, restoredFixture, mixed, rustAfterMixed, manifest, testFixture, newerMain, mergedMain, focusOn } = focusedHistory(root)
  const run = focusedRunner(root, base)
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
  assertForkFallback(root, { base, env, run, focused, newBranch, focusOn, debugRecall })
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
  const { scripts } = JSON.parse(readFileSync(repoPath('package.json'), 'utf8'))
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
