import { test } from 'node:test'
import assert from 'node:assert/strict'
import { rmSync, symlinkSync, utimesSync, writeFileSync, mkdirSync } from 'node:fs'
import { spawnSync } from 'node:child_process'

import { join, relative, sep } from 'node:path'
import { changedFiles, compareRuns, DELETED, snapshot } from "./output-equivalence.mjs"

import { run, withTemporary, changes } from '../../../npm/test/support/output-equivalence.mjs'

/** Spelling controls include real files, absent entries and POSIX link leaves. */
function snapshotSpellings({ root, reports, tree, viaParent, links }) {
return [
      [reports, tree.map((key) => [key, key.endsWith('.json') ? 'file' : 'directory'])],
      [`${reports}${sep}`, null],
      [`${reports}${sep}${sep}`, null],
      // Interpolated, not `join`ed: `join` would normalize the dot segments away before `snapshot` sees them.
      [`${root}${sep}x${sep}..${sep}reports`, null],
      [relative(process.cwd(), reports) || '.', null],
      [join(root, 'baseline.json'), [[join(root, 'baseline.json'), 'file']]],
      [`${join(root, 'baseline.json')}${sep}`, [[join(root, 'baseline.json'), 'file']]],
      [join(root, 'absent'), []],
      [`${join(root, 'absent', 'deeper')}${sep}`, []],
      ...(links
        ? [
            [join(root, 'dir-link'), [[join(root, 'dir-link'), 'link']]],
            [`${join(root, 'dir-link')}${sep}`, [[join(root, 'dir-link'), 'link']]],
            [join(root, 'file-link'), [[join(root, 'file-link'), 'link']]],
            [join(root, 'dangling'), [[join(root, 'dangling'), 'link']]],
            // A link above the location is the configured path, not output: walked, keyed as spelled.
            [
              viaParent,
              tree.map((key) => [key.replace(reports, viaParent), key.endsWith('.json') ? 'file' : 'directory']),
            ],
          ]
        : []),
    ]
}

/** A missing location snapshots as empty; a file location records one file; a directory records its tree. */
test('snapshot records what exists and nothing for a missing location', () =>
  withTemporary((root) => {
    assert.equal(snapshot(join(root, 'absent', 'reports')).size, 0)
    writeFileSync(join(root, 'baseline.json'), '[]')
    assert.deepEqual(
      [...snapshot(join(root, 'baseline.json')).values()].map((entry) => entry.kind),
      ['file'],
    )
    mkdirSync(join(root, 'reports', 'nested'), { recursive: true })
    writeFileSync(join(root, 'reports', 'nested', 'a.json'), '{}')
    assert.deepEqual(
      [...snapshot(join(root, 'reports')).keys()],
      [join(root, 'reports'), join(root, 'reports', 'nested'), join(root, 'reports', 'nested', 'a.json')],
    )
  }))

/** Links, the location itself included, are leaves recorded by target: a loop or a link outside is never followed. */
test('snapshot treats symbolic links as leaves', { skip: process.platform === 'win32' }, () =>
  withTemporary((root) => {
    const reports = join(root, 'reports')
    const outside = join(root, 'outside')
    mkdirSync(reports)
    mkdirSync(outside)
    writeFileSync(join(outside, 'secret.json'), '{}')
    symlinkSync(reports, join(reports, 'loop'))
    symlinkSync(outside, join(reports, 'out'))
    assert.deepEqual(
      [...snapshot(reports).keys()].sort(),
      [reports, join(reports, 'loop'), join(reports, 'out')].sort(),
    )
    assert.deepEqual(snapshot(join(reports, 'out')).get(join(reports, 'out')), { kind: 'link', target: outside })
    // A trailing separator still names the link, not the directory it points to.
    assert.deepEqual(
      [...snapshot(`${join(reports, 'out')}/`)],
      [[join(reports, 'out'), { kind: 'link', target: outside }]],
    )
  }),
)

/**
 * Every spelling of a location records the same entries under the same absolute keys, and a snapshot
 * taken through one spelling and compared through another reports no change: path spelling must never
 * invent or hide output. Links at or below the resolved location are leaves recorded by target; a link
 * above it is part of the configured path, traversed and kept as spelled in the keys.
 */
test('snapshot keys do not depend on how a location is spelled', () =>
  withTemporary((root) => {
    const reports = join(root, 'reports')
    mkdirSync(join(reports, 'nested'), { recursive: true })
    writeFileSync(join(reports, 'vitest-dedup.json'), '{}')
    writeFileSync(join(reports, 'nested', 'a.json'), '{}')
    writeFileSync(join(root, 'baseline.json'), '[]')
    const tree = [
      reports,
      join(reports, 'vitest-dedup.json'),
      join(reports, 'nested'),
      join(reports, 'nested', 'a.json'),
    ]
    const links = process.platform !== 'win32'
    if (links) {
      mkdirSync(join(root, 'outside'))
      writeFileSync(join(root, 'outside', 'secret.json'), '{}')
      symlinkSync(join(root, 'outside'), join(root, 'dir-link'))
      symlinkSync(join(root, 'baseline.json'), join(root, 'file-link'))
      symlinkSync(join(root, 'missing'), join(root, 'dangling'))
      symlinkSync(root, join(root, 'parent-link'))
    }
    const viaParent = links ? join(root, 'parent-link', 'reports') : null
    // [spelling, expected entries as [key, kind]]
    const rows = snapshotSpellings({ root, reports, tree, viaParent, links })
    const expectedTree = rows[0][1]
    for (const [spelling, expected] of rows) {
      const entries = [...snapshot(spelling)]
        .map(([key, entry]) => [key, entry.kind])
        .sort(([a], [b]) => a.localeCompare(b))
      assert.deepEqual(
        entries,
        [...(expected ?? expectedTree)].sort(([a], [b]) => a.localeCompare(b)),
        spelling,
      )
    }
    // A snapshot through one spelling, compared through another, shows no change.
    for (const [first] of rows.slice(0, 5)) {
      for (const [second] of rows.slice(0, 5))
        assert.deepEqual(changedFiles(second, snapshot(first)), [], `${first} then ${second}`)
    }
  }))

/** A location under a file (ENOTDIR) is absent, not an error, so a parent replaced by a file reports deletions. */
test('a location under a file snapshots as empty', () =>
  withTemporary((root) => {
    writeFileSync(join(root, 'file.json'), '{}')
    assert.equal(snapshot(join(root, 'file.json', 'not-a-location')).size, 0)
    const reports = join(root, 'reports')
    const nested = join(reports, 'nested')
    mkdirSync(nested, { recursive: true })
    writeFileSync(join(nested, 'a.json'), '{}')
    const before = snapshot(nested)
    rmSync(reports, { recursive: true })
    writeFileSync(reports, 'now a file')
    assert.deepEqual(changedFiles(nested, before), [[join(nested, 'a.json'), DELETED]])
  }))

/** A FIFO, inside a location or as the location itself, fails instead of blocking or passing silently. */
test('snapshot rejects unsupported file types', { skip: process.platform === 'win32' }, () =>
  withTemporary((root) => {
    assert.equal(spawnSync('mkfifo', [join(root, 'pipe')]).status, 0)
    assert.throws(() => snapshot(root), /unsupported file type in a write location/)
    assert.throws(() => snapshot(join(root, 'pipe')), /unsupported file type in a write location/)
  }),
)

/** Created, rewritten (by time or, within one tick, by bytes) and deleted files are changes; untouched ones are not. */
test('changed files are what a run created, rewrote or deleted', () =>
  withTemporary((root) => {
    const kept = join(root, 'kept.json')
    const same = join(root, 'same-bytes.json')
    const tick = join(root, 'same-tick.json')
    const gone = join(root, 'gone.json')
    const replaced = join(root, 'replaced.json')
    for (const path of [kept, same, tick, gone, replaced]) {
      writeFileSync(path, '{}')
      utimesSync(path, 1, 1)
    }
    const before = snapshot(root)
    writeFileSync(same, '{}')
    writeFileSync(tick, '{"a":1}')
    utimesSync(tick, 1, 1)
    rmSync(gone)
    rmSync(replaced)
    mkdirSync(replaced)
    writeFileSync(join(root, 'created.json'), 'new')
    assert.deepEqual(changes(root, before), [
      [join(root, 'created.json'), 'new'],
      [gone, DELETED],
      [replaced, DELETED],
      [same, '{}'],
      [tick, '{"a":1}'],
    ])
    assert.deepEqual(changes(root, snapshot(root)), [])
  }))

/** A deletion, a link and file content never compare equal to each other, even content spelling a marker. */
test('deleted files and links have their own states', () => {
  /** A run whose only file is `value`. */
  const file = (value) => run({ files: new Map([['report', value]]) })
  assert.deepEqual(compareRuns(file(DELETED), file(Buffer.from('<deleted>'))), [
    { part: 'file:report', baseline: 'deleted', candidate: 'present' },
  ])
  assert.deepEqual(compareRuns(file(DELETED), file('<deleted>')), [
    { part: 'file:report', baseline: 'deleted', candidate: 'present' },
  ])
  assert.deepEqual(compareRuns(file({ link: 'a' }), file({ link: 'b' })), [
    { part: 'file:report', baseline: 'link -> a', candidate: 'link -> b' },
  ])
  assert.deepEqual(compareRuns(file(DELETED), file(DELETED)), [])
  assert.deepEqual(compareRuns(file({ link: 'a' }), file({ link: 'a' })), [])
  // Each side's path replacements apply to link targets, as to file contents.
  const sides = { baseline: [['/tmp/scratch', '<output>']], candidate: [['/work/report', '<output>']] }
  assert.deepEqual(compareRuns(file({ link: '/tmp/scratch/r.json' }), file({ link: '/work/report/r.json' }), sides), [])
  assert.deepEqual(
    compareRuns(file({ link: '/tmp/scratch/r.json' }), file({ link: '/work/report/s.json' }), sides).map(
      ({ part }) => part,
    ),
    ['file:report'],
  )
})
