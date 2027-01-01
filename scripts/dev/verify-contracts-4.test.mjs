import assert from 'node:assert/strict'
import { spawnSync } from "node:child_process"
import { mkdirSync, readFileSync, writeFileSync } from "node:fs"

import { delimiter, dirname, join } from "node:path"
import { test } from 'node:test'
import { changedPaths, rootModules, commands, hookCommands, hookScope, quickCommands, quickRustTests } from "./verify.mjs"

import { oid, zero, git, fixture, withGitleaks, commitChanges, plannedChecks, prePush, npmChain, LAYOUT, quick, reached, QUICK_INVENTORY, QUICK_EXCLUSIONS, assertQuick, repoPath } from "../../npm/test/support/verify.mjs"
import { gitEnvironment } from '../../npm/test/support/git.mjs'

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
  const { paths } = changedPaths(root, { env: gitEnvironment() })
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
  assert.deepEqual(changedPaths(root, { env: gitEnvironment(), update: { revision: proposed, remotes: new Set([oid]), branches: true } }), { paths: ['README.md'], reason: 'remote head unavailable: merge base with origin/main' })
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
  const run = spawnSync('sh', [repoPath('.githooks/pre-push')], { cwd: root, env: gitEnvironment(), input, encoding: 'utf8' })
  assert.equal(run.status, 0, run.stderr)
  assert.equal(run.stderr.trim(), 'REFS=2')
}))

test('docs-only shell hooks execute static subprocesses, never Cargo, and propagate a selected failure', () => fixture(root => {
  const before = commitChanges(root, {
    'scripts/dev/verify.mjs': readFileSync(repoPath('scripts/dev/verify.mjs'), 'utf8'),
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
    const commit = spawnSync('sh', [repoPath('.githooks/pre-commit')], { cwd: root, env, encoding: 'utf8' })
    assert.equal(commit.status, 0, commit.stderr)
    const proposed = commitChanges(root, { 'README.md': '# After\n' })
    const input = `refs/heads/topic ${proposed} refs/heads/topic ${before}\n`
    const push = spawnSync('sh', [repoPath('.githooks/pre-push')], { cwd: root, env, input, encoding: 'utf8' })
    assert.equal(push.status, 0, push.stderr)
    const expected = ['check:action-pins', 'check:release-workflow', 'check:versions', 'check:docs', 'check:names', 'skills:check'].map(gate => 'run ' + gate)
    assert.deepEqual(readFileSync(log, 'utf8').trim().split('\n'), [...expected, ...expected])
    const failed = spawnSync('sh', [repoPath('.githooks/pre-push')], { cwd: root, env: { ...env, FAIL_DOCS: '1' }, input, encoding: 'utf8' })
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
    const run = spawnSync('sh', [repoPath('.githooks/pre-push')], { cwd: root, env, input, encoding: 'utf8' })
    assert.notEqual(run.status, 0)
    assert.doesNotMatch(run.stderr, /driver should not run/)
  })
}))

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
