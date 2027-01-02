import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import { MINIMUM_SCORE, MINIMUM_SCORED, NEXT_CORE, SCOPE, TARGET_SCORE, TRACE, isScoreableExit, runCli, scopeArguments, selectScope } from './check-mutation-score.mjs'

const mutants = (counts) =>
  Object.entries(counts).flatMap(([file, n]) => Array.from({ length: n }, () => ({ file })))

const REAL_SCOPE_COUNTS = Object.fromEntries(
  SCOPE.map((entry) => [entry.file, entry.minimumMutants + 10]),
)

/**
 * Return a fixture reader that normalizes path separators and throws an ENOENT-shaped error
 * for absent files.
 */
function fakeRead(files) {
  return (path) => {
    const key = path.replaceAll('\\', '/')
    if (!(key in files)) {
      const error = new Error(`ENOENT: no such file or directory, open '${key}'`)
      error.code = 'ENOENT'
      throw error
    }
    return files[key]
  }
}

/** A report shaped like a real one: enough scored mutants to clear MINIMUM_SCORED. */
function fullReport(overrides = {}) {
  const scored = Math.max(MINIMUM_SCORED, 100)
  const caught = overrides.caught ?? Math.ceil(scored * MINIMUM_SCORE / 100)
  const missed = overrides.missed ?? (scored - caught)
  const timeout = overrides.timeout ?? 0
  const unviable = overrides.unviable ?? 12
  const success = overrides.success ?? 0
  const total = caught + missed + timeout + unviable + success
  return {
    caught,
    missed,
    timeout,
    unviable,
    success,
    total_mutants: total,
    outcomes: [
      { scenario: 'Baseline', summary: overrides.baseline ?? 'Success' },
      ...Array.from({ length: total }, () => ({ scenario: {}, summary: 'CaughtMutant' })),
    ],
  }
}

/**
 * Run the mutation gate against in-memory report and mutant-list fixtures, returning its
 * status and report lines.
 */
function cli(reportOverrides, { path = 'mutants.out/outcomes.json', argv = [path] } = {}) {
  const files = {
    [path]: JSON.stringify(fullReport(reportOverrides)),
    'mutants.out/mutants.json': JSON.stringify(mutants(REAL_SCOPE_COUNTS)),
  }
  return runCli(argv, { read: fakeRead(files) })
}

test('the CLI accepts a real-shaped report above the floor', () => {
  const { status, out, err } = cli({})
  assert.equal(status, 0, err.join('\n'))
  const { caught, missed } = fullReport()
  assert.ok(out[0].startsWith(`ok: mutation score ${(100 * caught / (caught + missed)).toFixed(1)}% >= ${MINIMUM_SCORE.toFixed(1)}%`), out[0])
  assert.ok(out[0].includes(`${caught}/${caught + missed} viable mutants caught`), out[0])
  assert.match(out[0], /Target 90\.0%/)
})

test('the CLI rejects a report whose unmutated baseline failed', () => {
  const { status, err } = cli({ baseline: 'Failure' })
  assert.equal(status, 1)
  assert.match(err.join('\n'), /unmutated baseline did not complete successfully/)
})

test('the CLI rejects a report with mutants left untested (success > 0)', () => {
  const { status, err } = cli({ caught: 395, missed: 745, success: 1 })
  assert.equal(status, 1)
  assert.match(err.join('\n'), /built but not tested; run cargo-mutants without --check/)
})

test('the CLI rejects a report with no viable mutants', () => {
  const { status, err } = cli({ caught: 0, missed: 0, unviable: 1171 })
  assert.equal(status, 1)
  assert.match(err.join('\n'), /did not produce any viable mutants/)
})

test('the CLI rejects a report scoring below the floor', () => {
  const scored = Math.max(MINIMUM_SCORED, 100)
  const caught = Math.ceil(scored * MINIMUM_SCORE / 100) - 1
  const { status, err } = cli({ caught, missed: scored - caught })
  assert.equal(status, 1)
  assert.ok(err.join('\n').includes(`is below ${MINIMUM_SCORE.toFixed(1)}%`), err.join('\n'))
})

test('the CLI rejects a missing report instead of reading it as a pass', () => {
  const { status, err } = runCli(['nowhere/outcomes.json'], { read: fakeRead({}) })
  assert.equal(status, 1)
  assert.match(err.join('\n'), /could not read a mutation report from nowhere\/outcomes\.json/)
})

test('the CLI rejects a report whose mutants do not match the declared scope', () => {
  const files = {
    'r/outcomes.json': JSON.stringify(fullReport({})),
    'r/mutants.json': JSON.stringify(mutants({ 'src/normal.rs': 80 })),
  }
  const { status, err } = runCli(['r/outcomes.json'], { read: fakeRead(files) })
  assert.equal(status, 1)
  assert.match(err.join('\n'), /form\.rs generated 0 mutants/)
})

test('the CLI honours an explicit threshold argument', () => {
  assert.equal(cli({}, { argv: ['mutants.out/outcomes.json', '30'] }).status, 0)
  assert.equal(cli({}, { argv: ['mutants.out/outcomes.json', '99'] }).status, 1)
})

test('the CLI rejects a blank or non-numeric threshold instead of reading it as zero', () => {
  // `Number('')` and `Number('  ')` are 0, which every score satisfies.
  for (const threshold of ['', '  ', 'abc', '30%']) {
    const { status, err } = cli({}, { argv: ['mutants.out/outcomes.json', threshold] })
    assert.equal(status, 1, JSON.stringify(threshold))
    assert.match(err.join('\n'), /minimumScore must be a percentage/, JSON.stringify(threshold))
  }
  assert.equal(cli({}, { argv: ['mutants.out/outcomes.json', '0'] }).status, 0)
})

test('--print-scope emits exactly the arguments the workflow passes to cargo-mutants', () => {
  const { status, out } = runCli(['--print-scope'])
  assert.equal(status, 0)
  assert.equal(out.join('\n'), scopeArguments().join(' '))
  assert.match(out.join('\n'), /^--file \S+( --file \S+)*$/)
})

test('only exit 0 and exit 2 from cargo-mutants are scoreable', () => {
  assert.equal(isScoreableExit(0), true)
  assert.equal(isScoreableExit(2), true)
  for (const code of [1, 3, 4, null]) assert.equal(isScoreableExit(code), false)
})

test('--run propagates a non-scoreable cargo-mutants exit instead of scoring the leftovers', () => {
  const spawn = (command, args) => {
    assert.equal(command, 'cargo')
    assert.deepEqual(args, ['mutants', ...scopeArguments(), '--jobs', '2'])
    return { status: 4 }
  }
  const { status, err } = runCli(['--run'], { read: fakeRead({}), spawn })
  assert.equal(status, 4)
  assert.match(err.join('\n'), /exited 4, which is not a scoreable outcome/)
})

test('--run reports a cargo-mutants that could not be launched at all', () => {
  const spawn = () => ({ error: new Error('spawn cargo ENOENT') })
  const { status, err } = runCli(['--run'], { read: fakeRead({}), spawn })
  assert.equal(status, 1)
  assert.match(err.join('\n'), /could not run cargo-mutants: spawn cargo ENOENT/)
})

test('--run scores the report it just produced', () => {
  const files = {
    'mutants.out/outcomes.json': JSON.stringify(fullReport({})),
    'mutants.out/mutants.json': JSON.stringify(mutants(REAL_SCOPE_COUNTS)),
  }
  const { status, out } = runCli(['--run'], { read: fakeRead(files), spawn: () => ({ status: 2 }) })
  assert.equal(status, 0)
  assert.match(out[0], /^cargo mutants --file/)
  assert.match(out[1], /^ok: mutation score/)
})

test('mutation gate comments use the equals form for named scopes', () => {
  const source = readFileSync(new URL('./check-mutation-score.mjs', import.meta.url), 'utf8')
  assert.doesNotMatch(source, /--scope\s+(?:next-core|trace)\b/)
})

test('named scopes require the equals form', () => {
  assert.equal(selectScope([]).scope, SCOPE)
  assert.equal(selectScope(['--scope=next-core']), NEXT_CORE)
  assert.equal(selectScope(['--scope=trace']), TRACE)
  assert.throws(() => selectScope(['--scope', 'next-core']), {
    message: /the named scopes are --scope=next-core and --scope=trace/,
  })
  assert.throws(() => selectScope(['--scope', 'trace']), {
    message: /the named scopes are --scope=next-core and --scope=trace/,
  })
  assert.ok(NEXT_CORE.scope.every(({ file }) => file.startsWith('src/normal')))
  assert.ok(NEXT_CORE.minimumScore > 0 && NEXT_CORE.minimumScore <= TARGET_SCORE)
  assert.ok(NEXT_CORE.minimumScored > 0)
  const printed = runCli(['--print-scope', '--scope=next-core'])
  assert.equal(printed.out.join(' '), scopeArguments(NEXT_CORE.scope).join(' '))
  const spawn = (command, args) => {
    assert.equal(command, 'cargo')
    assert.deepEqual(args, ['mutants', ...scopeArguments(NEXT_CORE.scope), '--jobs', '2'])
    return { status: 4 }
  }
  const run = runCli(['--run', '--scope=next-core'], { read: fakeRead({}), spawn })
  assert.equal(run.status, 4)
})

test('unknown named scopes are refused', () => {
  const unknown = runCli(['--print-scope', '--scope=everything'])
  assert.equal(unknown.status, 1)
  assert.match(unknown.err.join('\n'), /unknown scope --scope=everything/)
})

test('the weekly mutation workflow omits the manual trace scope', () => {
  const workflow = readFileSync(new URL('../../.github/workflows/mutants.yml', import.meta.url), 'utf8')
  const activeWorkflow = workflow
    .split('\n')
    .filter((line) => !line.trimStart().startsWith('#'))
    .map((line) => line.replace(/\s+#.*$/, ''))
    .join('\n')
  const scheduled = [...activeWorkflow.matchAll(/^\s*script:\s*['"]?(mutants(?::[a-z-]+)?)['"]?\s*$/gm)]
    .map((match) => match[1])
  assert.deepEqual(scheduled, ['mutants:next-core'])
  assert.doesNotMatch(activeWorkflow, /mutants:trace|--scope=trace/)
})
