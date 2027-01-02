import { test } from 'node:test'
import assert from 'node:assert/strict'
import { existsSync, lstatSync, chmodSync, readFileSync, rmSync, symlinkSync, utimesSync, writeFileSync, mkdirSync } from 'node:fs'
import { spawnSync } from 'node:child_process'

import { dirname, join, relative, sep } from 'node:path'
import { compareRuns, pairRuns } from "./output-equivalence.mjs"

import { run, withTemporary, describe, withPairedReports } from "../../../npm/test/support/output-equivalence.mjs"

/**
 * Paired runs: a pre-existing file is not output, each run's changes inside the locations are, the
 * candidate starts from the pre-baseline state, and how a location is spelled changes nothing.
 */
test("paired runs compare each run's changes from one starting state", () =>
  withTemporary((root) => {
    const reports = join(root, 'reports')
    const report = join(reports, 'vitest-dedup.json')
    const baselineFile = join(root, 'fresh', 'baseline.json')
    /** Starts from one stale report and no `fresh` directory. */
    const seed = () => {
      rmSync(join(root, 'fresh'), { recursive: true, force: true })
      rmSync(reports, { recursive: true, force: true })
      mkdirSync(reports)
      writeFileSync(report, 'stale')
      utimesSync(report, 1, 1)
    }
    /** A run writing `content` as its report and baseline, plus a file outside both locations. */
    const write = (content) => () => {
      writeFileSync(report, content)
      mkdirSync(dirname(baselineFile), { recursive: true })
      writeFileSync(baselineFile, content)
      writeFileSync(join(root, 'fresh', 'unrelated.txt'), content)
      return run()
    }
    let started
    /** The candidate records what it starts from, then writes `content`. */
    const candidate = (content) => () => {
      started = [readFileSync(report, 'utf8'), existsSync(join(root, 'fresh'))]
      return write(content)()
    }
    const spellings = [
      [reports, baselineFile],
      [`${reports}${sep}`, `${root}${sep}x${sep}..${sep}fresh${sep}baseline.json`],
      [relative(process.cwd(), reports) || '.', relative(process.cwd(), baselineFile)],
    ]
    for (const locations of spellings) {
      seed()
      const [baselineRun, candidateRun] = pairRuns(locations, write('same'), candidate('same'))
      assert.deepEqual(started, ['stale', false], String(locations))
      assert.deepEqual([...candidateRun.files.keys()].sort(), [report, baselineFile].sort(), String(locations))
      assert.deepEqual(compareRuns(baselineRun, candidateRun), [], String(locations))
      seed()
      assert.deepEqual(
        compareRuns(...pairRuns(locations, write('a'), candidate('b')))
          .map(({ part }) => part)
          .sort(),
        [`file:${baselineFile}`, `file:${report}`].sort(),
        String(locations),
      )
      seed()
      // Nothing rewritten: the stale report is not output on either side.
      assert.deepEqual(
        pairRuns(
          locations,
          () => run(),
          () => run(),
        ).map(({ files }) => files.size),
        [0, 0],
        String(locations),
      )
    }
  }))

/** Nested locations restore once, from the outer one, so a parent replaced by a link is never written through. */
test('nested locations never restore through a replaced parent', { skip: process.platform === 'win32' }, () =>
  withTemporary((root) => {
    const reports = join(root, 'reports')
    const outside = join(root, 'outside')
    for (const locations of [
      [join(reports, 'a.json'), reports],
      [reports, join(reports, 'a.json')],
    ]) {
      rmSync(reports, { recursive: true, force: true })
      rmSync(outside, { recursive: true, force: true })
      mkdirSync(reports)
      mkdirSync(outside)
      writeFileSync(join(reports, 'a.json'), 'original')
      writeFileSync(join(outside, 'a.json'), 'outside')
      /** Replaces the report directory with a link to `outside`. */
      const swap = () => {
        rmSync(reports, { recursive: true })
        symlinkSync(outside, reports)
        return run()
      }
      pairRuns(locations, swap, () => run())
      assert.equal(readFileSync(join(outside, 'a.json'), 'utf8'), 'outside', String(locations))
      assert.ok(lstatSync(reports).isDirectory(), String(locations))
      assert.equal(readFileSync(join(reports, 'a.json'), 'utf8'), 'original', String(locations))
    }
  }),
)

/**
 * Red paths: a failing run, snapshot or restore surfaces its error and never lets the candidate start
 * from a changed or half-restored location; a failed baseline is still undone.
 */
test('a failing baseline restores the report and never starts the candidate', () =>
  withPairedReports(({ reports, report, state, candidate }) => {
    const expected = describe(reports)
    const baseline = () => {
      writeFileSync(report, 'partial')
      mkdirSync(join(reports, 'created', 'deep'), { recursive: true })
      throw new Error('baseline failed')
    }
    assert.throws(() => pairRuns([reports], baseline, candidate), /baseline failed/)
    assert.equal(state.candidateRan, false)
    assert.deepEqual(describe(reports), expected)
  }))

test('a failing candidate starts only after the original report is restored', () =>
  withPairedReports(({ reports, report }) => {
    let started
    const baseline = () => { writeFileSync(report, 'baseline'); return run() }
    const candidate = () => { started = readFileSync(report, 'utf8'); throw new Error('candidate failed') }
    assert.throws(() => pairRuns([reports], baseline, candidate), /candidate failed/)
    assert.equal(started, 'original')
  }))

test('an unsupported existing entry prevents either paired run', { skip: process.platform === 'win32' ? 'named pipes require POSIX' : false }, () =>
  withPairedReports(({ reports, state, candidate }) => {
    assert.equal(spawnSync('mkfifo', [join(reports, 'pipe')]).status, 0)
    let baselineRan = false
    const baseline = () => { baselineRan = true; return run() }
    assert.throws(() => pairRuns([reports], baseline, candidate), /unsupported file type/)
    assert.equal(baselineRan, false)
    assert.equal(state.candidateRan, false)
  }))

test('an unsupported entry created by the baseline is removed before refusing the candidate', { skip: process.platform === 'win32' ? 'named pipes require POSIX' : false }, () =>
  withPairedReports(({ reports, state, candidate }) => {
    const pipe = join(reports, 'made')
    const baseline = () => { assert.equal(spawnSync('mkfifo', [pipe]).status, 0); return run() }
    assert.throws(() => pairRuns([reports], baseline, candidate), /unsupported file type/)
    assert.equal(state.candidateRan, false)
    assert.equal(lstatSync(pipe, { throwIfNoEntry: false }), undefined)
  }))

const permissionSkip = process.platform === 'win32' ? 'POSIX directory permissions required' : process.getuid?.() === 0 ? 'root bypasses POSIX directory permissions' : false

/** Both original failures survive in order, including the actual restore permission error. */
function assertPairedFailures(error, baselineError) {
  assert.ok(error instanceof AggregateError)
  assert.equal(error.errors.length, 2)
  assert.equal(error.errors[0], baselineError)
  assert.match(error.errors[1]?.code ?? '', /^(EACCES|EPERM|ENOTEMPTY)$/)
  return true
}

test('a failed restore refuses the candidate', { skip: permissionSkip }, () =>
  withPairedReports(({ reports, state, candidate, sealed, seal }) => {
    try {
      assert.throws(() => pairRuns([reports], seal, candidate), /EACCES|EPERM|ENOTEMPTY/)
      assert.equal(state.candidateRan, false)
    } finally { chmodSync(sealed, 0o700) }
  }))

test('both a baseline failure and its failed restore remain visible in order', { skip: permissionSkip }, () =>
  withPairedReports(({ reports, state, candidate, sealed, seal }) => {
    const baselineError = new Error('baseline failed')
    const baseline = () => { seal(); throw baselineError }
    try {
      assert.throws(() => pairRuns([reports], baseline, candidate), error => assertPairedFailures(error, baselineError))
      assert.equal(state.candidateRan, false)
    } finally { chmodSync(sealed, 0o700) }
  }))

test('one failed restore does not stop other locations from being restored', { skip: permissionSkip }, () =>
  withPairedReports(({ root, reports, state, candidate, sealed, seal }) => {
    const other = join(root, 'other')
    mkdirSync(other); writeFileSync(join(other, 'report.json'), 'original')
    const baselineError = new Error('baseline failed')
    const baseline = () => { seal(); writeFileSync(join(other, 'report.json'), 'partial'); throw baselineError }
    try {
      assert.throws(() => pairRuns([reports, other], baseline, candidate), error => assertPairedFailures(error, baselineError))
      assert.equal(state.candidateRan, false)
      assert.equal(readFileSync(join(other, 'report.json'), 'utf8'), 'original')
    } finally { chmodSync(sealed, 0o700) }
  }))
