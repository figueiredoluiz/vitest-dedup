import { test } from 'node:test'
import assert from 'node:assert/strict'



import { resolve } from 'node:path'
import { compareRuns, firstDifference, normalize, outputArgument, summarize, versionReplacements, writeLocations } from './output-equivalence.mjs'

import { run } from '../../../npm/test/support/output-equivalence.mjs'

/** Both `--name VALUE` and `--name=VALUE` are found; a trailing flag without a value is not. */
test('option values are found in both spellings', () => {
  const spaced = ['.', '--reporters', 'json', '--output', 'report', '--no-metrics']
  assert.deepEqual(outputArgument(spaced), { index: 3, inline: false, value: 'report' })
  assert.deepEqual(outputArgument(['.', '--output=report']), { index: 1, inline: true, value: 'report' })
  assert.equal(outputArgument(['.', '--reporters', 'terminal']), null)
  assert.equal(outputArgument(['.', '--output']), null)
  assert.deepEqual(outputArgument(['.', '--baseline-from-ref', 'HEAD', '--baseline=b.json'], '--baseline'), {
    index: 3,
    inline: true,
    value: 'b.json',
  })
  assert.equal(outputArgument(['.', '--baseline-from-ref', 'HEAD'], '--baseline'), null)
})

/** One file per file reporter, named from `--output`; only `--update-baseline` writes `--baseline`. */
test('write locations follow the reporters, the output stem and the baseline flags', () => {
  const cwd = resolve('/project')
  const at = (path) => resolve('/project', path)
  assert.deepEqual(writeLocations(['.', '--reporters', 'terminal'], cwd), [])
  assert.deepEqual(writeLocations(['.', '--reporters', 'jsonl'], cwd), [])
  assert.deepEqual(writeLocations(['.'], cwd), [])
  assert.deepEqual(writeLocations(['.', '--reporters', 'json'], cwd), [at('reports/vitest-dedup.json')])
  assert.deepEqual(writeLocations(['.', '--reporters=json,html,sarif', '--output', 'out/r'], cwd), [
    at('out/r.json'),
    at('out/r.html'),
    at('out/r.sarif'),
  ])
  assert.deepEqual(writeLocations(['.', '--reporters', 'jsonl,json', '--output=r'], cwd), [at('r.json')])
  assert.deepEqual(writeLocations(['.', '--reporters', 'json', '--baseline', 'b.json'], cwd), [
    at('reports/vitest-dedup.json'),
  ])
  assert.deepEqual(writeLocations(['.', '--reporters', 'json', '--baseline', 'b.json', '--update-baseline'], cwd), [
    at('reports/vitest-dedup.json'),
    at('b.json'),
  ])
  assert.deepEqual(writeLocations(['.', '--update-baseline', '--baseline=b.json'], cwd), [at('b.json')])
  assert.deepEqual(writeLocations(['.', '--update-baseline'], cwd), [])
  assert.deepEqual(writeLocations(['--version'], cwd), [])
  // Words after `--` are paths, not options.
  assert.deepEqual(writeLocations(['--', '--reporters', 'json'], cwd), [])
})

/** The analyzer appends the extension to the stem's last component, whatever the stem looks like. */
test("report paths follow the analyzer's stem rule", () => {
  const cwd = resolve('/project')
  const json = (output) => writeLocations(['.', '--reporters', 'json', '--output', output], cwd)[0]
  assert.equal(json('a/b.c'), resolve('/project/a/b.c.json'))
  assert.equal(json('a/b/'), resolve('/project/a/b.json'))
  assert.equal(json('a/b/.'), resolve('/project/a/b.json'))
  // No last component to extend: the analyzer puts its default stem inside the directory.
  assert.equal(json('.'), resolve('/project/vitest-dedup.json'))
  assert.equal(json('..'), resolve('/vitest-dedup.json'))
  assert.equal(json('../r'), resolve('/r.json'))
  assert.equal(json('/abs/r'), resolve('/abs/r.json'))
})

/** The analyzer leaves `..` to the filesystem, which follows a link in front of it; this check cannot. */
test('a .. after a named component in a write location is refused', () => {
  const cwd = resolve('/project')
  for (const output of ['a/../b', 'a/..', '/abs/x/../y']) {
    assert.throws(
      () => writeLocations(['.', '--reporters', 'json', '--output', output], cwd),
      /unsupported write location/,
      output,
    )
  }
  assert.throws(
    () => writeLocations(['.', '--update-baseline', '--baseline', 'dir/../b.json'], cwd),
    /unsupported write location/,
  )
  // Nothing is written without a file reporter, so the same spelling is not a problem there.
  assert.deepEqual(writeLocations(['.', '--reporters', 'terminal', '--output', 'a/../b'], cwd), [])
})

/** `--output` and `--baseline` are global: whichever side of `check` comes last wins, so every one is watched. */
test('global options given before and after check are all watched', () => {
  const cwd = resolve('/project')
  const at = (path) => resolve('/project', path)
  const args = ['--output', 'a', 'check', 'p', '--output', 'b', '--reporters', 'json']
  assert.deepEqual(writeLocations(args, cwd), [at('a.json'), at('b.json')])
  const update = ['--baseline', 'x.json', 'check', '--baseline=y.json', '--update-baseline']
  assert.deepEqual(writeLocations(update, cwd), [at('x.json'), at('y.json')])
})

/** Clap appends repeated `--reporters`, so a later occurrence still selects a file report. */
test('repeated --reporters all select reports', () => {
  const cwd = resolve('/project')
  const at = (path) => resolve('/project', path)
  assert.deepEqual(writeLocations(['.', '--reporters', 'terminal', '--reporters', 'json', '--output', 'r'], cwd), [
    at('r.json'),
  ])
  assert.deepEqual(writeLocations(['.', '--reporters=json', '--reporters', 'html,sarif', '--output=r'], cwd), [
    at('r.json'),
    at('r.html'),
    at('r.sarif'),
  ])
})

/** The version is rewritten only where the analyzer prints it, never in a title or path that contains it. */
test('version replacements cover the printed contexts only', () => {
  const replacements = versionReplacements(['0.7.0', '0.6.0'])
  const rewrite = (text, scope = 'stdout') => normalize(text, replacements, scope)
  assert.equal(rewrite('VitestDedup v0.7.0'), 'VitestDedup v0.6.0')
  assert.equal(rewrite('vitest-dedup 0.7.0'), 'vitest-dedup 0.6.0')
  assert.equal(rewrite('  "semanticVersion": "0.7.0",', 'sarif'), '  "semanticVersion": "0.6.0",')
  assert.equal(rewrite('"semanticVersion": "0.7.0"', 'sarif'), '"semanticVersion": "0.6.0"')
  // A path or title that spells the field is content.
  assert.equal(rewrite('missing /x/"semanticVersion": "0.7.0"', 'sarif'), 'missing /x/"semanticVersion": "0.7.0"')
  // Each rule applies only to the output the version is printed in: an HTML report embedding a test
  // source, or stderr, that has the same line is content.
  assert.equal(rewrite('VitestDedup v0.7.0', 'file'), 'VitestDedup v0.7.0')
  assert.equal(rewrite('VitestDedup v0.7.0', 'stderr'), 'VitestDedup v0.7.0')
  assert.equal(rewrite('vitest-dedup 0.7.0', 'sarif'), 'vitest-dedup 0.7.0')
  assert.equal(rewrite('  "semanticVersion": "0.7.0",', 'stdout'), '  "semanticVersion": "0.7.0",')
  assert.equal(rewrite('  "semanticVersion": "0.7.0",', 'file'), '  "semanticVersion": "0.7.0",')
  assert.equal(rewrite('{"titles":["accepts 0.7.0"]}'), '{"titles":["accepts 0.7.0"]}')
  assert.equal(rewrite('path/to/0.7.0/file'), 'path/to/0.7.0/file')
  // A title that contains a printed context is still content.
  assert.equal(rewrite('{"titles":["accepts VitestDedup v0.7.0"]}'), '{"titles":["accepts VitestDedup v0.7.0"]}')
  assert.equal(rewrite('  VitestDedup v0.7.0'), '  VitestDedup v0.7.0')
  assert.equal(rewrite('accepts vitest-dedup 0.7.0'), 'accepts vitest-dedup 0.7.0')
  assert.equal(rewrite('x\nVitestDedup v0.7.0\ny'), 'x\nVitestDedup v0.6.0\ny')
  assert.equal(rewrite('VitestDedup v0.7.01'), 'VitestDedup v0.7.01')
})

/** Timing values and replacements are erased; every other number survives, so counts still compare. */
test('normalization erases timing, peak RSS and replacements but keeps other numbers', () => {
  assert.equal(normalize('Found 2 findings.\nDetection time: 41.7 ms'), 'Found 2 findings.\nDetection time: 0 ms')
  assert.equal(normalize('Detection time: 3 ms'), 'Detection time: 0 ms')
  // Timing and peak RSS are stdout facts; the same lines in a file or on stderr are content.
  for (const scope of ['file', 'stderr', 'sarif']) {
    assert.notEqual(normalize('Detection time: 1 ms', [], scope), normalize('Detection time: 2 ms', [], scope))
    assert.notEqual(
      normalize('{"type":"memory","peakRssBytes":1}', [], scope),
      normalize('{"type":"memory","peakRssBytes":2}', [], scope),
    )
  }
  const memory = '{"type":"memory","retainedBytes":2269,"peakRssBytes":6782976,"bytesPerTest":1134}'
  assert.equal(normalize(memory), '{"type":"memory","retainedBytes":2269,"peakRssBytes":0,"bytesPerTest":1134}')
  // Only a `memory` record carries the process figure; the same text elsewhere is content.
  assert.notEqual(normalize('{"peakRssBytes":1}'), normalize('{"peakRssBytes":2}'))
  assert.notEqual(
    normalize('    --> a.test.ts:1:1  "peakRssBytes":1'),
    normalize('    --> a.test.ts:1:1  "peakRssBytes":2'),
  )
  assert.notEqual(
    normalize('{"type":"finding","titles":["peakRssBytes\\":1"]}'),
    normalize('{"type":"finding","titles":["peakRssBytes\\":2"]}'),
  )
  assert.equal(
    normalize('x\n{"type":"memory","a":1,"peakRssBytes":5,"b":2}\ny'),
    'x\n{"type":"memory","a":1,"peakRssBytes":0,"b":2}\ny',
  )
  assert.equal(
    normalize('/tmp/a/vitest-dedup.json 0.7.0', [
      ['/tmp/a', '<output>'],
      ['0.7.0', '0.6.0'],
    ]),
    '<output>/vitest-dedup.json 0.6.0',
  )
  // Only the footer line is timing: the same words inside content are compared as they are.
  assert.notEqual(normalize('{"titles":["Detection time: 1 ms"]}'), normalize('{"titles":["Detection time: 2 ms"]}'))
  assert.notEqual(normalize('  Detection time: 1 ms'), normalize('  Detection time: 2 ms'))
  assert.equal(normalize('a\nDetection time: 1 ms\nb'), 'a\nDetection time: 0 ms\nb')
  // A replacement never rewrites part of a longer number.
  assert.equal(
    normalize('v10.7.0 v0.7.0 v0.7.01 0.7.0.1 0.7.0', [['0.7.0', '0.6.0']]),
    'v10.7.0 v0.6.0 v0.7.01 0.7.0.1 0.6.0',
  )
  assert.equal(normalize('a $& b', [['a', '$&']]), '$& $& b')
  // Only the two named fields are erased: a changed count or retained figure is a difference.
  assert.notEqual(normalize('Analyzed 369 tests'), normalize('Analyzed 370 tests'))
  assert.notEqual(normalize('"retainedBytes":1'), normalize('"retainedBytes":2'))
  assert.notEqual(normalize('Detection time: fast'), normalize('Detection time: slow'))
})

/** The first differing line is reported with both sides, including a missing trailing line. */
test('first difference names the line and both sides', () => {
  assert.equal(firstDifference('a\nb', 'a\nb'), null)
  assert.deepEqual(firstDifference('a\nb', 'a\nc'), { line: 2, baseline: 'b', candidate: 'c' })
  assert.deepEqual(firstDifference('a', 'a\nb'), { line: 2, baseline: '<end>', candidate: 'b' })
})

/** Identical runs compare equal; an exit, stream or file change is each reported as its own part. */
test('runs differing in exit, stream or file content are reported per part', () => {
  const files = new Map([['vitest-dedup.json', '{"findings":1,"peakRssBytes":3}']])
  assert.deepEqual(compareRuns(run({ files }), run({ files: new Map(files) })), [])
  // Files are compared exactly: no stdout normalization reaches them.
  const changed = new Map([['vitest-dedup.json', '{"findings":1,"peakRssBytes":9}']])
  assert.deepEqual(
    compareRuns(run({ files }), run({ files: changed })).map((d) => d.part),
    ['file:vitest-dedup.json'],
  )
  assert.deepEqual(
    compareRuns(run({ stdout: 'Detection time: 1 ms\n' }), run({ stdout: 'Detection time: 9 ms\n' })),
    [],
  )
  assert.deepEqual(compareRuns(run(), run({ status: 1 })), [{ part: 'exit', baseline: 0, candidate: 1 }])
  assert.deepEqual(compareRuns(run(), run({ signal: 'SIGKILL', status: null })), [
    { part: 'exit', baseline: 0, candidate: 'SIGKILL' },
  ])
  assert.deepEqual(
    compareRuns(run({ stderr: 'warn' }), run()).map((d) => d.part),
    ['stderr'],
  )
})

/** A report written by only one side is a difference, not a silent skip. */
test('a file present on one side only is a difference', () => {
  const files = new Map([['vitest-dedup.json', '{}']])
  assert.deepEqual(compareRuns(run({ files }), run({ files: new Map() })), [
    { part: 'file:vitest-dedup.json', baseline: 'present', candidate: 'missing' },
  ])
})

/** Each side's own replacements map its output directory to one token, so differing paths agree. */
test('side-specific replacements reconcile output directories', () => {
  const baseline = run({ stdout: 'wrote /tmp/scratch/vitest-dedup.json' })
  const candidate = run({ stdout: 'wrote /work/report/vitest-dedup.json' })
  assert.equal(compareRuns(baseline, candidate).length, 1)
  assert.deepEqual(
    compareRuns(baseline, candidate, {
      baseline: [['/tmp/scratch', '<output>']],
      candidate: [['/work/report', '<output>']],
    }),
    [],
  )
})

/** A suite with no invocation fails the verdict even when nothing mismatched. */
test('summary fails on mismatches and on suites that made no invocation', () => {
  const clean = { suite: 'corpus', differences: [] }
  const dirty = { suite: 'recall', differences: [{ part: 'exit' }] }
  assert.equal(summarize([clean], ['corpus']).ok, true)
  const empty = summarize([clean], ['corpus', 'recall'])
  assert.deepEqual([empty.ok, empty.empty], [false, ['recall']])
  const mismatch = summarize([clean, dirty], ['corpus', 'recall'])
  assert.deepEqual(
    [mismatch.ok, mismatch.mismatches.length, mismatch.invocations],
    [false, 1, { corpus: 1, recall: 1 }],
  )
})

/** Output that is not valid UTF-8 compares by its exact bytes; valid text is still normalized. */
test('binary output compares by bytes', () => {
  /** A run whose stdout and report are `bytes`. */
  const out = (bytes) => run({ stdout: Buffer.from(bytes), files: new Map([['report.bin', Buffer.from(bytes)]]) })
  assert.deepEqual(
    compareRuns(out([0xff]), out([0xfe])).map(({ part }) => part),
    ['stdout', 'file:report.bin'],
  )
  assert.deepEqual(compareRuns(out([0xff]), out([0xff])), [])
  assert.deepEqual(
    compareRuns(out([0xff]), out([0x78])).map(({ part }) => part),
    ['stdout', 'file:report.bin'],
  )
  assert.deepEqual(
    compareRuns(
      run({ stdout: Buffer.from('Detection time: 3 ms') }),
      run({ stdout: Buffer.from('Detection time: 9 ms') }),
    ),
    [],
  )
})

/** A byte-order mark is content: output that gains or loses one differs. */
test('a byte-order mark is not dropped', () => {
  /** A run whose report is `bytes`. */
  const report = (bytes) => run({ files: new Map([['vitest-dedup.json', Buffer.from(bytes)]]) })
  const bom = [0xef, 0xbb, 0xbf, 0x7b, 0x7d]
  assert.deepEqual(
    compareRuns(report(bom), report([0x7b, 0x7d])).map(({ part }) => part),
    ['file:vitest-dedup.json'],
  )
  assert.deepEqual(compareRuns(report(bom), report(bom)), [])
})
