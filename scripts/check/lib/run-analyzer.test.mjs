// The shared analyzer invocation's process, framing and failure contracts.
import assert from 'node:assert/strict'
import { join } from 'node:path'
import test from 'node:test'

import { defaultBinary, isCompletedAnalysisExit, parseJsonl, runAnalyzerJsonl } from './run-analyzer.mjs'

test('a run that never finishes is stopped at its time limit and reported as such', () => {
  assert.throws(() => runAnalyzerJsonl(process.execPath,
    ['-e', 'setInterval(() => {}, 1000)', '--'], {}, { timeoutMs: 200 }),
  /did not finish within 0\.2 s and was stopped/)
})

test('the default binary carries .exe on Windows and nothing elsewhere', () => {
  assert.equal(defaultBinary({ platform: 'win32' }), './target/release/vitest-dedup.exe')
  assert.equal(defaultBinary({ platform: 'linux' }), './target/release/vitest-dedup')
  assert.equal(defaultBinary({ platform: 'darwin' }), './target/release/vitest-dedup')
})

test('an absolute root keeps the same name under its target directory', () => {
  assert.equal(defaultBinary({ platform: 'win32', root: '/repo' }), join('/repo', 'target', 'release', 'vitest-dedup.exe'))
  assert.equal(defaultBinary({ platform: 'linux', root: '/repo' }), join('/repo', 'target', 'release', 'vitest-dedup'))
})

test('the running platform is the default, so the gates need no argument', () => {
  assert.equal(defaultBinary(), `./target/release/vitest-dedup${process.platform === 'win32' ? '.exe' : ''}`)
})

for (const code of [0, 1]) {
  test(`completed exit ${code} retains records, stderr and caller arguments`, () => {
    const source = `console.error('notice'); console.log('');
      console.log(JSON.stringify({type:'summary', args:process.argv.slice(1), marker:process.env.Q2_MARKER}));
      process.exitCode = ${code}`
    const result = runAnalyzerJsonl(process.execPath, ['-e', source, '--', 'owned-input'], { Q2_MARKER: 'kept' })
    assert.deepEqual(result.records, [{ type: 'summary', args: ['owned-input', '--reporters', 'jsonl'], marker: 'kept' }])
    assert.equal(result.stderr.trim(), 'notice')
  })
}

test('empty output remains empty, while crashes and startup errors cannot become clean runs', () => {
  assert.deepEqual(runAnalyzerJsonl(process.execPath, ['-e', '', '--']), { records: [], stderr: '' })
  assert.throws(() => runAnalyzerJsonl(process.execPath,
    ['-e', "console.error('owned failure'); process.exitCode=2", '--']),
  /exited 2[\s\S]*owned failure/)
  assert.throws(() => runAnalyzerJsonl(join('missing-q2-binary', 'analyzer'), []), /ENOENT/)
})

test('signal termination is an operational failure', { skip: process.platform === 'win32' }, () => {
  assert.throws(() => runAnalyzerJsonl(process.execPath,
    ['-e', "process.kill(process.pid,'SIGTERM')", '--']), /signal SIGTERM/)
})

test('JSONL framing preserves record order and rejects malformed or untyped records with location', () => {
  assert.deepEqual(parseJsonl('\n {"type":"test"}\r\n\n{"type":"summary"}\n'),
    [{ type: 'test' }, { type: 'summary' }])
  for (const invalid of ['not json', 'null', '[]', '42', '"text"', '{}', '{"type":1}']) {
    assert.throws(() => parseJsonl(`{"type":"test"}\n\n${invalid}\n`), /JSONL line 3/)
  }
})

test('only clean and findings exits carry a completed quality result', () => {
  assert.equal(isCompletedAnalysisExit(0), true)
  assert.equal(isCompletedAnalysisExit(1), true)
  assert.equal(isCompletedAnalysisExit(2), false)
  assert.equal(isCompletedAnalysisExit(null), false)
})
