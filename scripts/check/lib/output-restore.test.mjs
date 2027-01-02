import { test } from 'node:test'
import assert from 'node:assert/strict'
import { existsSync, linkSync, lstatSync, chmodSync, mkdtempSync, readdirSync, readFileSync, rmSync, symlinkSync, utimesSync, writeFileSync, mkdirSync } from 'node:fs'
import { spawn } from 'node:child_process'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { compareRuns, missingAncestor, pairRuns, readRecords, restore, snapshot, versionReplacements } from './output-equivalence.mjs'

import { run, withTemporary, describe, withPairedReports } from "../../../npm/test/support/output-equivalence.mjs"

/** Each mutation changes one kind of entry while leaving the outside file intact. */
function restoreChanges(root, reports, outside, links) {
return [
      ['rewrite', () => writeFileSync(join(reports, 'kept.json'), 'changed')],
      [
        'same tick',
        () => {
          writeFileSync(join(reports, 'kept.json'), 'kept.jsoX')
          utimesSync(join(reports, 'kept.json'), 1, 1)
        },
      ],
      [
        'create',
        () => {
          mkdirSync(join(reports, 'new', 'deep'), { recursive: true })
          writeFileSync(join(reports, 'new', 'deep', 'x.json'), 'x')
        },
      ],
      ['delete', () => rmSync(join(reports, 'gone.json'))],
      [
        'file to directory',
        () => {
          rmSync(join(reports, 'to-dir.json'))
          mkdirSync(join(reports, 'to-dir.json'))
        },
      ],
      [
        'directory to file',
        () => {
          rmSync(join(reports, 'dir'), { recursive: true })
          writeFileSync(join(reports, 'dir'), 'file')
        },
      ],
      [
        'hard link to an outside file',
        () => {
          rmSync(join(reports, 'kept.json'))
          linkSync(outside, join(reports, 'kept.json'))
        },
      ],
      ...(links
        ? [
            ['create link', () => symlinkSync(outside, join(reports, 'new-link'))],
            [
              'retarget link',
              () => {
                rmSync(join(reports, 'link'))
                symlinkSync('gone.json', join(reports, 'link'))
              },
            ],
            ['delete link', () => rmSync(join(reports, 'link'))],
            [
              'location replaced by a link',
              () => {
                rmSync(reports, { recursive: true })
                symlinkSync(root, reports)
              },
            ],
          ]
        : []),
    ]
}

/** Every kind of change a run can make is undone by `restore`, and nothing outside the location changes. */
test('restore returns a location to its snapshot', () =>
  withTemporary((root) => {
    const reports = join(root, 'reports')
    const outside = join(root, 'outside.json')
    const links = process.platform !== 'win32'
    /** Builds the same starting tree in `reports`. */
    const seed = () => {
      rmSync(reports, { recursive: true, force: true })
      mkdirSync(join(reports, 'dir'), { recursive: true })
      for (const name of ['kept.json', 'gone.json', 'to-dir.json']) writeFileSync(join(reports, name), name)
      writeFileSync(join(reports, 'dir', 'inner.json'), 'inner')
      if (links) symlinkSync('kept.json', join(reports, 'link'))
      writeFileSync(outside, 'outside')
    }
    // [name, change a run makes]
    const rows = restoreChanges(root, reports, outside, links)
    for (const [name, change] of rows) {
      seed()
      const expected = describe(reports)
      const before = snapshot(reports)
      change()
      restore(reports, before)
      assert.deepEqual(describe(reports), expected, name)
      assert.equal(readFileSync(outside, 'utf8'), 'outside', name)
      assert.ok(lstatSync(reports).isDirectory(), name)
    }
  }))

/** A file restore recreates keeps its permission bits, so restoring never widens access to a private file. */
test("restore keeps a file's permissions", { skip: process.platform === 'win32' }, () =>
  withTemporary((root) => {
    const reports = join(root, 'reports')
    const secret = join(reports, 'secret.json')
    mkdirSync(reports)
    writeFileSync(secret, 'private')
    chmodSync(secret, 0o600)
    const before = snapshot(reports)
    writeFileSync(secret, 'changed')
    chmodSync(secret, 0o644)
    restore(reports, before)
    // One read of the restored file: its mode and bytes from the same descriptor.
    const restored = snapshot(secret).get(secret)
    assert.equal(restored.mode & 0o777, 0o600)
    assert.equal(restored.bytes.toString(), 'private')
  }),
)

/** A location inside another through a symbolic link is rejected before either run: the outer snapshot stops at the link. */
test(
  'paired runs reject a location reached through a link inside another',
  { skip: process.platform === 'win32' },
  () =>
    withTemporary((root) => {
      const reports = join(root, 'reports')
      mkdirSync(reports)
      mkdirSync(join(root, 'elsewhere'))
      symlinkSync(join(root, 'elsewhere'), join(reports, 'linked'))
      let ran = false
      /** Records that a run started. */
      const mark = () => {
        ran = true
        return run()
      }
      assert.throws(
        () => pairRuns([reports, join(reports, 'linked', 'baseline.json')], mark, mark),
        /unsupported write location .* through the symbolic link/,
      )
      // The outer location itself a link, with the nested one its direct child.
      assert.throws(
        () => pairRuns([join(reports, 'linked'), join(reports, 'linked', 'a.json')], mark, mark),
        /through the symbolic link/,
      )
      assert.equal(ran, false)
      // Control: the same nesting through a real directory is accepted.
      mkdirSync(join(reports, 'real'))
      assert.deepEqual(
        pairRuns([reports, join(reports, 'real', 'baseline.json')], mark, mark).map(({ files }) => files.size),
        [0, 0],
      )
    }),
)

/** Restoring a location that was missing removes every directory a run created on the way to it. */
test('restore removes the missing ancestors a run created', () =>
  withTemporary((root) => {
    const location = join(root, 'fresh', 'deep', 'baseline.json')
    const ancestor = missingAncestor(location)
    assert.equal(ancestor, join(root, 'fresh'))
    assert.equal(missingAncestor(root), null)
    // A dangling link exists as a link; a path under a file does not exist.
    if (process.platform !== 'win32') {
      symlinkSync(join(root, 'nowhere'), join(root, 'dangling'))
      assert.equal(missingAncestor(join(root, 'dangling')), null)
    }
    writeFileSync(join(root, 'file.json'), '{}')
    assert.equal(missingAncestor(join(root, 'file.json', 'child')), join(root, 'file.json', 'child'))
    const before = snapshot(ancestor)
    mkdirSync(dirname(location), { recursive: true })
    writeFileSync(location, '[]')
    restore(ancestor, before)
    assert.equal(existsSync(join(root, 'fresh')), false)
  }))

/** Timestamp and permissions are observable state, not just equal report bytes. */
test('restoring an existing file preserves its original mtime and mode', { skip: process.platform === 'win32' ? 'POSIX mode bits required' : false }, () =>
  withPairedReports(({ report }) => {
    chmodSync(report, 0o640); utimesSync(report, 12345, 12345)
    const before = lstatSync(report)
    const saved = snapshot(report)
    writeFileSync(report, 'changed'); chmodSync(report, 0o600); utimesSync(report, 23456, 23456)
    restore(report, saved)
    const after = lstatSync(report)
    assert.equal(readFileSync(report, 'utf8'), 'original')
    assert.equal(after.mtimeMs, before.mtimeMs)
    assert.equal(after.mode & 0o777, before.mode & 0o777)
  }))

/** Parallel shims each write their own record file; every record is read back whole, however large. */
test('shim records are separate files read back whole', async () => {
  const root = mkdtempSync(join(tmpdir(), 'equivalence-test-'))
  try {
    const large = 'x'.repeat(256 * 1024)
    const script = join(root, 'writer.mjs')
    writeFileSync(
      script,
      `import { writeRecord } from ${JSON.stringify(new URL('./output-equivalence.mjs', import.meta.url).href)};
for (let index = 0; index < 5; index += 1) writeRecord(process.argv[2], { suite: "cli", index, payload: "x".repeat(${large.length}) });`,
    )
    const records = join(root, 'records')
    mkdirSync(records)
    /** Runs one writer process to completion and resolves with its exit code. */
    const writer = () =>
      new Promise((done) => spawn(process.execPath, [script, records], { stdio: 'ignore' }).on('exit', done))
    assert.deepEqual(await Promise.all(Array.from({ length: 6 }, writer)), Array(6).fill(0))
    const read = readRecords(records)
    assert.equal(readdirSync(records).length, 30)
    assert.equal(read.length, 30)
    assert.ok(read.every((record) => record.payload === large))
  } finally {
    rmSync(root, { recursive: true, force: true })
  }
})

/** The version difference reaches the SARIF file only through its own rule, and stdout through its own. */
test('compareRuns reconciles the version in stdout and in a SARIF file, nowhere else', () => {
  const candidate = versionReplacements(['0.7.0', '0.6.0'])
  const sarif = (version) => new Map([['/out/r.sarif', `{\n  "semanticVersion": "${version}",\n  "x": 1\n}`]])
  const html = (version) => new Map([['/out/r.html', `<pre>\nVitestDedup v${version}\n</pre>`]])
  const compare = (baseline, candidateRun) => compareRuns(baseline, candidateRun, { candidate })
  assert.deepEqual(compare(run({ files: sarif('0.6.0') }), run({ files: sarif('0.7.0') })), [])
  assert.deepEqual(compare(run({ stdout: 'VitestDedup v0.6.0\n' }), run({ stdout: 'VitestDedup v0.7.0\n' })), [])
  assert.deepEqual(
    compare(run({ files: html('0.6.0') }), run({ files: html('0.7.0') })).map((d) => d.part),
    ['file:/out/r.html'],
  )
  assert.deepEqual(
    compare(run({ stderr: 'VitestDedup v0.6.0\n' }), run({ stderr: 'VitestDedup v0.7.0\n' })).map((d) => d.part),
    ['stderr'],
  )
})
