import assert from 'node:assert/strict'
import { writeFileSync } from 'node:fs'
import { join } from 'node:path'
import test from 'node:test'
import { mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { scopeDiff } from './verify.mjs'
import { fixtureGit, gitEnvironment } from '../../npm/test/support/git.mjs'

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
