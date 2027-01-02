// Tree comparisons use committed owned fixtures independent of caller configuration.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, readFileSync, realpathSync, renameSync, rmSync, symlinkSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import test from 'node:test'


import { caseDigest, readLabelChanges, runGit } from "./corpus-comparison.mjs"

/** Fixture commits ignore caller Git configuration, including signing and global excludes. */
function fixtureGit(args, cwd) {
  const env = Object.fromEntries(Object.entries(process.env).filter(([key]) => !key.startsWith('GIT_')))
  return execFileSync('git', ['-c', 'user.name=t', '-c', 'user.email=t@example.com', ...args], {
    cwd, encoding: 'utf8', env: { ...env, GIT_CONFIG_NOSYSTEM: '1', GIT_CONFIG_GLOBAL: process.platform === 'win32' ? 'NUL' : '/dev/null' },
  })
}

/** A throwaway git repository with a corpus at `recall/`, committed once. */
function repo(makeCases, files = {}, { corpusAtTop = false } = {}) {
  const top = realpathSync(mkdtempSync(join(tmpdir(), 'label-repo-')))
  const cases = typeof makeCases === 'function' ? makeCases(top) : makeCases
  const run = (args) => fixtureGit(args, top)
  const root = corpusAtTop ? top : join(top, 'recall')
  mkdirSync(root, { recursive: true })
  writeFileSync(join(root, 'manifest.json'), JSON.stringify({ cases }))
  const put = (name, content) => {
    mkdirSync(dirname(join(root, name)), { recursive: true })
    writeFileSync(join(root, name), content)
  }
  for (const [name, content] of Object.entries(files)) put(name, content)
  run(['init', '-q'])
  run(['add', '--force', '-A'])
  run(['commit', '-q', '-m', 'base'])
  return { top, root, run, put, changes: (manifestCases = cases, ref = 'HEAD') => readLabelChanges({ root, ref, manifestCases, git: run }) }
}

test('cases new, with other expectations, or reading other files are named with the reason', () => {
  const was = [
    { name: 'same', path: 'same', rule: 'r' },
    { name: 'relabelled', path: 'relabelled', rule: 'r' },
    { name: 'edited', path: 'edited', rule: 'r' },
  ]
  const { changes, put } = repo(was, { 'same/a.ts': '1', 'relabelled/a.ts': '1', 'edited/a.ts': '1' })
  const stamped = (c) => ({ ...c, origin: 'real', verdict: 'reviewed', classifiedAt: '2026-10-20' })
  const now = [stamped(was[0]), { ...was[1], rule: 'other' }, was[2], { name: 'fresh', path: 'fresh', rule: 'r' }]
  put('edited/a.ts', '2')
  const reasons = changes(now)
  assert.deepEqual([...reasons.keys()].sort(), ['edited', 'fresh', 'relabelled'])
  assert.match(reasons.get('fresh'), /new case, absent at HEAD/)
  assert.match(reasons.get('relabelled'), /expectations differ/)
  assert.match(reasons.get('edited'), /files or configuration differ/)
  assert.equal(reasons.has('same'), false, 'provenance labels alone are not a change')
  assert.throws(() => changes(now, 'no-such-ref'), /failed/)
})

test('what a case reads is compared whatever git would call the change', () => {
  const cases = ['a', 'b', 'c', 'd'].map((name) => ({ name, path: name }))
  const { changes, put, top } = repo(cases, { 'a/x.ts': 'a body long enough to be recognised as a rename target', 'b/y.ts': '1', 'c/z.ts': '1', 'd/w.ts': '1' })
  assert.equal(changes().size, 0)
  renameSync(join(top, 'recall', 'a', 'x.ts'), join(top, 'recall', 'b', 'x.ts'))
  put('c/new.ts', 'untracked')
  put('d/é-ü.ts', 'non-ascii name that git quotes')
  assert.deepEqual([...changes().keys()].sort(), ['a', 'b', 'c', 'd'], 'a moved, an added, an untracked and a quoted file')
})

test('the baseline tree is the whole checkout even when git runs from a subdirectory', () => {
  const cases = [{ name: 'a', path: 'a' }]
  const { top, root, put } = repo(cases, { 'a/x.ts': '1' })
  mkdirSync(join(top, 'tools'))
  const below = (args) => runGit(['-c', 'user.name=t', '-c', 'user.email=t@example.com', ...args], join(top, 'tools'))
  assert.equal(readLabelChanges({ root, ref: 'HEAD', manifestCases: cases, git: below }).size, 0)
  put('a/x.ts', '2')
  assert.deepEqual([...readLabelChanges({ root, ref: 'HEAD', manifestCases: cases, git: below }).keys()], ['a'])
})

test('a corpus outside the checkout cannot be compared with a ref of it', () => {
  const { top, run } = repo([{ name: 'a', path: 'a' }], { 'a/x.ts': '1' })
  const elsewhere = realpathSync(mkdtempSync(join(tmpdir(), 'other-corpus-')))
  assert.throws(
    () => readLabelChanges({ root: elsewhere, ref: 'HEAD', manifestCases: [], git: run }),
    new RegExp(`outside the checkout at ${top.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}`),
  )
})

test('case paths are read as the runner reads them', () => {
  const cases = [{ name: 'dot', path: './a/' }, { name: 'slash', path: 'b/' }, { name: 'plain', path: 'c' }]
  const { changes, put } = repo(cases, { 'a/x.ts': '1', 'b/y.ts': '1', 'c/z.ts': '1' })
  put('a/x.ts', '2')
  put('b/y.ts', '2')
  assert.deepEqual([...changes().keys()].sort(), ['dot', 'slash'])
})

test('a case rooted at . owns every file of the corpus, whether it sits below the top or is the top', () => {
  for (const corpusAtTop of [false, true]) {
    const cases = [{ name: 'whole', path: '.' }]
    const { changes, put } = repo(cases, { 'x.test.ts': 'one' }, { corpusAtTop })
    assert.equal(changes().size, 0)
    put('x.test.ts', 'two')
    assert.deepEqual([...changes().keys()], ['whole'], String(corpusAtTop))
  }
})

test('the nearest configuration governs a case, an explicit one replaces the search, and a shadowed one does not count', () => {
  const { changes, put, top } = repo(
    (top) => [
      { name: 'nearest', path: 'sub/c' },
      { name: 'shadowed', path: 'sub/s' },
      { name: 'explicit', path: 'e', arguments: ['--config', '../shared.json'] },
      { name: 'absolute', path: 'f', arguments: ['-c', join(top, 'abs.json')] },
    ],
    { 'sub/c/x.ts': '1', 'sub/s/x.ts': '1', 'sub/s/.vitest-dedup.json': '{}', 'e/x.ts': '1', 'f/x.ts': '1', 'shared.json': '{}', '../abs.json': '{}' },
  )
  assert.equal(changes().size, 0)
  put('.vitest-dedup.json', '{"rules":{}}')
  assert.deepEqual([...changes().keys()], ['nearest'], 'only the case with no nearer file and no explicit one')
  put('../.vitest-dedup.json', '{"rules":{}}')
  assert.deepEqual([...changes().keys()], ['nearest'], 'a repository-level file, past the corpus, is shadowed the same way')
  put('shared.json', '{"rules":{}}')
  assert.deepEqual([...changes().keys()].sort(), ['explicit', 'nearest'], 'the explicit file itself changed')
  writeFileSync(join(top, 'abs.json'), '{"rules":{}}')
  assert.deepEqual([...changes().keys()].sort(), ['absolute', 'explicit', 'nearest'], 'an absolute --config inside the checkout is mapped into the baseline tree')
})

test('a case digest looks for configuration no higher than the top of its tree', () => {
  const outer = mkdtempSync(join(tmpdir(), 'digest-top-'))
  const top = join(outer, 'tree')
  mkdirSync(join(top, 'case'), { recursive: true })
  writeFileSync(join(top, 'case', 'x.ts'), '1')
  const digest = () => caseDigest({ root: top, top }, top, { name: 'c', path: 'case' })
  const before = digest()
  writeFileSync(join(outer, '.vitest-dedup.json'), '{}')
  assert.equal(digest(), before, 'a file above the tree is not part of it')
  writeFileSync(join(top, '.vitest-dedup.json'), '{}')
  assert.notEqual(digest(), before, 'one at the top is')
})

test('ignore files, absolute case paths and provenance-only manifest edits are read as the analyzer reads them', () => {
  const { changes, put, root } = repo(
    (top) => [
      { name: 'ignored', path: 'sub/ignored' },
      { name: 'sibling', path: 'other' },
      { name: 'absolute', path: join(top, 'recall', 'absolute') },
    ],
    { 'sub/ignored/a.ts': '1', 'other/b.ts': '1', 'absolute/x.ts': '1' },
  )
  const base = JSON.parse(readFileSync(join(root, 'manifest.json'), 'utf8')).cases
  assert.equal(changes(base.map((c) => ({ ...c, classifiedAt: '2026-10-21' }))).size, 0, 'provenance alone changes nothing')
  put('sub/.gitignore', 'a.ts\n')
  assert.deepEqual([...changes().keys()], ['ignored'], 'an ignore file above one case changes which of its files are analyzed')
  put('absolute/x.ts', '2')
  assert.deepEqual([...changes().keys()].sort(), ['absolute', 'ignored'], 'an absolute case path is placed in each tree')
})

test('the analyzer\'s own ignore file above a case is part of what the case reads', () => {
  const { changes, put } = repo([{ name: 'c', path: 'sub/c' }, { name: 'other', path: 'other' }], { 'sub/c/a.ts': '1', 'other/b.ts': '1' })
  put('sub/.vitest-dedupignore', 'a.ts\n')
  assert.deepEqual([...changes().keys()], ['c'])
})

test('a case that owns the manifest does not change when only its provenance labels do', () => {
  const { changes, root } = repo([{ name: 'whole', path: '.' }], { 'x.ts': '1' })
  const base = JSON.parse(readFileSync(join(root, 'manifest.json'), 'utf8')).cases
  writeFileSync(join(root, 'manifest.json'), JSON.stringify({ cases: base.map((c) => ({ ...c, classifiedAt: '2026-10-21' })) }))
  assert.equal(changes(base).size, 0)
})


test('a file turned into a symlink, and a link into the checkout, are read as the analyzer meets them', () => {
  const { changes, top, put } = repo(
    [{ name: 'files', path: 'files' }, { name: 'linked', path: 'linked' }],
    { 'files/a.ts': 'same', 'files/b.ts': 'same', 'linked/x.ts': '1', '../settings.json': '{}' },
  )
  const root = join(top, 'recall')
  assert.equal(changes().size, 0)
  rmSync(join(root, 'files', 'b.ts'))
  symlinkSync('a.ts', join(root, 'files', 'b.ts'))
  assert.deepEqual([...changes().keys()], ['files'], 'identical bytes, but the walk skips a symlink')
  symlinkSync(join(top, 'settings.json'), join(root, 'linked', '.vitest-dedup.json'))
  assert.deepEqual([...changes().keys()].sort(), ['files', 'linked'], 'a new configuration link')
  fixtureGit(['add', '--force', '-A'], top)
  fixtureGit(['commit', '-q', '-m', 'links'], top)
  assert.equal(changes().size, 0)
  put('../settings.json', '{"rules":{}}')
  assert.deepEqual([...changes().keys()], ['linked'], 'the target of an absolute link into the checkout is read from each tree')
})

test('a configuration outside the checkout, and an absolute link to a directory, are read the same way in both trees', () => {
  const elsewhere = realpathSync(mkdtempSync(join(tmpdir(), 'shared-config-')))
  writeFileSync(join(elsewhere, 'config.json'), '{}')
  const { top, put } = repo(
    () => [{ name: 'outside', path: 'outside', arguments: ['--config', join(elsewhere, 'config.json')] }, { name: 'dir', path: 'dir' }],
    { 'outside/x.ts': '1', 'real/y.ts': '1' },
  )
  const root = join(top, 'recall')
  symlinkSync(join(root, 'real'), join(root, 'dir'))
  fixtureGit(['add', '--force', '-A'], top)
  fixtureGit(['commit', '-q', '-m', 'link'], top)
  const cases = JSON.parse(readFileSync(join(root, 'manifest.json'), 'utf8')).cases
  const changed = () => readLabelChanges({ root, ref: 'HEAD', manifestCases: cases, git: (args) => runGit(args, top) })
  assert.equal(changed().size, 0, 'an unchanged shared configuration does not make a case look changed')
  put('real/y.ts', '2')
  assert.deepEqual([...changed().keys()], ['dir'], 'the target of an absolute directory link is read from each tree')
  writeFileSync(join(elsewhere, 'config.json'), '{"rules":{}}')
  assert.equal(changed().has('outside'), false, 'a file outside the checkout is the same file in both, so it cannot be attributed')
})

test('a case path that is a symlink is read from where the analyzer reads its configuration', () => {
  const { top } = repo([{ name: 'alias', path: 'alias' }], { 'suite/case/x.ts': '1', 'suite/.vitest-dedup.json': '{}' })
  rmSync(join(top, 'recall', 'alias'), { force: true })
  symlinkSync(join('suite', 'case'), join(top, 'recall', 'alias'))
  fixtureGit(['add', '--force', '-A'], top)
  fixtureGit(['commit', '-q', '-m', 'alias'], top)
  const reasons = (manifestCases) => readLabelChanges({ root: join(top, 'recall'), ref: 'HEAD', manifestCases, git: (args) => runGit(args, top) })
  assert.equal(reasons([{ name: 'alias', path: 'alias' }]).size, 0)
  writeFileSync(join(top, 'recall', 'suite', '.vitest-dedup.json'), '{"rules":{}}')
  assert.deepEqual([...reasons([{ name: 'alias', path: 'alias' }]).keys()], ['alias'])
})


test('matcher lists are sets and key order is nothing', () => {
  const matcher = { rule: 'r', titles: ['x', 'y'], locations: ['p:1', 'p:2'] }
  const other = { rule: 'r', titles: ['z', 'w'] }
  const cases = [{ name: 'a', path: 'a', expectedFindings: [matcher, other] }]
  const { changes } = repo(cases, { 'a/x.ts': '1' })
  const flipped = [{ expectedFindings: [{ titles: ['w', 'z'], rule: 'r' }, { locations: ['p:2', 'p:1'], titles: ['y', 'x'], rule: 'r' }], path: 'a', name: 'a' }]
  assert.equal(changes(flipped).size, 0)
  assert.equal(changes([{ ...cases[0], expectedFindings: [matcher] }]).size, 1, 'a dropped matcher is a change')
})
