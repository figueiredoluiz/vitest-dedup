import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { writeFileSync } from 'node:fs'
import { join } from 'node:path'
import test from 'node:test'
import { mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { fileURLToPath } from 'node:url'
import { scopeDiff } from './verify.mjs'
import { fixtureGit, gitEnvironment } from '../../npm/test/support/git.mjs'

test('staged fixture links keep their blobs out of inherited foreign repositories', t => {
  const foreign = mkdtempSync(join(tmpdir(), 'foreign-link-'))
  t.after(() => rmSync(foreign, { recursive: true, force: true }))
  fixtureGit(foreign, ['init', '-q'])
  const before = fixtureGit(foreign, ['count-objects', '-v'])
  const fixtureModule = new URL('../../npm/test/support/verify.mjs', import.meta.url).href
  const source = `import assert from 'node:assert/strict'
    import { execFileSync } from 'node:child_process'
    import { realpathSync } from 'node:fs'
    import { fixture, git, stageLink, withGitleaks } from ${JSON.stringify(fixtureModule)}
    fixture(root => {
      stageLink(root, 'Cargo.toml', 'source.txt')
      const blob = git(root, 'rev-parse', ':Cargo.toml')
      assert.equal(git(root, 'cat-file', '-p', blob), 'source.txt')
      git(root, '-c', 'core.hooksPath=/dev/null', 'commit', '-qm', 'fixture link')
      assert.match(git(root, 'ls-tree', 'HEAD', 'Cargo.toml'), /^120000 blob /)
      withGitleaks(0, env => {
        const top = execFileSync('git', ['rev-parse', '--show-toplevel'], { cwd: root, env, encoding: 'utf8' }).trim()
        assert.equal(realpathSync(top), realpathSync(root))
      })
    })`
  const gitDir = join(foreign, '.git')
  for (const selectors of [
    {},
    { GIT_DIR: gitDir },
    { GIT_OBJECT_DIRECTORY: join(gitDir, 'objects') },
    { GIT_DIR: gitDir, GIT_WORK_TREE: foreign, GIT_INDEX_FILE: join(gitDir, 'index') },
  ]) {
    execFileSync(process.execPath, ['--input-type=module', '-e', source], {
      env: { ...gitEnvironment(), ...selectors }, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'],
    })
    assert.equal(fixtureGit(foreign, ['count-objects', '-v']), before, JSON.stringify(selectors))
  }
})

test('verifier API fixtures use their own Git context under foreign selectors', t => {
  const foreign = mkdtempSync(join(tmpdir(), 'foreign-context-'))
  t.after(() => rmSync(foreign, { recursive: true, force: true }))
  fixtureGit(foreign, ['init', '-q'])
  const before = fixtureGit(foreign, ['count-objects', '-v'])
  const cases = [
    ['./verify.test.mjs', 'snapshot checks the staged bytes and excludes dirty and untracked inputs'],
    ['./verify-contracts-2.test.mjs', 'main installer routes to worktree configuration'],
    ['./verify-contracts-3.test.mjs', 'incremental docs push skips earlier Rust work, but a new branch includes it'],
    ['./verify-contracts-4.test.mjs', 'the shell hook forwards every remote baseline to a shared proposed driver'],
    ['./verify-contracts-5.test.mjs', 'the quick scope is the working tree against main, untracked files included'],
  ]
  for (const selectors of [{}, { GIT_DIR: join(foreign, '.git') },
    { GIT_OBJECT_DIRECTORY: join(foreign, '.git', 'objects') }]) {
    for (const [file, name] of cases) {
      const env = { ...gitEnvironment(), ...selectors }
      delete env.NODE_TEST_CONTEXT
      const output = execFileSync(process.execPath, ['--test', '--test-reporter=tap',
        '--test-name-pattern', `^${name}$`, fileURLToPath(new URL(file, import.meta.url))], {
        env, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'],
      }).replaceAll('\r\n', '\n')
      assert.match(output, /^# pass 1$/m, name)
      assert.match(output, /^# fail 0$/m, name)
      assert.equal(fixtureGit(foreign, ['count-objects', '-v']), before, name)
    }
  }
})

test('scopeDiff uses the merge base with origin/main rather than only the most recent commit', t => {
  const root = mkdtempSync(join(tmpdir(), 'scope-base-'))
  t.after(() => rmSync(root, { recursive: true, force: true }))
  const git = (...args) => fixtureGit(root, args)
  git('init', '-q')
  writeFileSync(join(root, 'base.rs'), 'fn base() {}\n')
  git('add', '.'); git('commit', '-qm', 'base')
  const base = git('rev-parse', 'HEAD')
  git('update-ref', 'refs/remotes/origin/main', base)
  writeFileSync(join(root, 'first.rs'), 'fn first() {}\n')
  git('add', '.'); git('commit', '-qm', 'first')
  writeFileSync(join(root, 'second.rs'), 'fn second() {}\n')
  git('add', '.'); git('commit', '-qm', 'second')
  const env = gitEnvironment()
  const whole = scopeDiff(root, { env })
  assert.match(whole, /first\.rs/)
  assert.match(whole, /second\.rs/)
  const parent = scopeDiff(root, { baseline: 'HEAD^', env })
  assert.doesNotMatch(parent, /first\.rs/)
  assert.match(parent, /second\.rs/)
  const proposed = scopeDiff(root, { revision: 'HEAD', env })
  assert.equal(proposed, whole)
})
