import assert from 'node:assert/strict'
import test from 'node:test'
import { MIN_ACTION_TESTS, runActionTests } from '../run-action-tests.mjs'
import { MIN_NPM_FILES, MIN_NPM_TESTS, runNpmTests } from '../run-npm-tests.mjs'

/** Capture one wrapper's injected child output and diagnostics without running another suite. */
function capture(run, extra = {}) {
  const written = [], errors = [], calls = []
  const status = run({
    run: (...args) => { calls.push(args); return '# pass 500\n# fail 0\n# skipped 0\n' },
    write: text => written.push(text), error: message => errors.push(message), ...extra,
  })
  return { status, written: written.join(''), errors, calls }
}

for (const run of [runActionTests, runNpmTests]) {
  test(`${run.name} uses an explicit file list and rejects child, parse and work failures`, () => {
    const good = capture(run)
    assert.equal(good.status, 0)
    assert.deepEqual(good.errors, [])
    assert.equal(good.calls.length, 1)
    assert.equal(good.calls[0][0], process.execPath)
    assert.equal(good.calls[0][1][0], '--test')
    assert.ok(good.calls[0][1].slice(1).every(file => file.endsWith('.test.mjs')))
    for (const output of ['# pass 0\n# fail 0\n', 'no summary', '# pass 500\n# fail 1\n']) {
      const bad = capture(run, { run: () => output })
      assert.equal(bad.status, 1)
      assert.equal(bad.errors.length, 1)
    }
    const failed = capture(run, { run: () => { throw Object.assign(new Error('child failed'), { stdout: '# pass 500\n# fail 0\n' }) } })
    assert.equal(failed.status, 1)
    assert.match(failed.errors[0], /failed/)
    const startup = new Error('could not spawn')
    assert.throws(() => capture(run, { run: () => { throw startup } }), error => error === startup)
  })
}

test('the npm wrapper rejects a vanished suite before starting a child', () => {
  let spawned = false
  const result = capture(runNpmTests, { read: () => ['ignored.txt'], run: () => { spawned = true } })
  assert.equal(result.status, 1)
  assert.equal(spawned, false)
  assert.match(result.errors[0], /found 0 npm test file/)
})

test('the Action wrapper resumes annotations before its own diagnostics', () => {
  const result = capture(runActionTests, { run: () => '::error::owned fixture\n# pass 500\n# fail 0' })
  const marker = result.written.match(/^::stop-commands::([^\n]+)\n/)[1]
  assert.ok(result.written.includes(`\n::${marker}::\nok: 500 action tests ran and passed.\n`))
})

for (const [run, floor] of [[runActionTests, MIN_ACTION_TESTS], [runNpmTests, MIN_NPM_TESTS]]) {
  test(`${run.name} accepts its measured work floor and refuses the lower neighbour`, () => {
    const summary = count => `# pass ${count}\n# fail 0\n# skipped 0\n`
    assert.equal(capture(run, { run: () => summary(floor) }).status, 0)
    const below = capture(run, { run: () => summary(floor - 1) })
    assert.equal(below.status, 1)
    assert.match(below.errors[0], new RegExp(`only ${floor - 1} test`))
  })
}

test('the npm file-population guard accepts the exact floor and refuses the lower neighbour', () => {
  const files = count => Array.from({ length: count }, (_, i) => `suite-${i}.test.mjs`)
  const at = capture(runNpmTests, { read: () => files(MIN_NPM_FILES) })
  assert.equal(at.status, 0)
  assert.equal(at.calls.length, 1)
  assert.equal(at.calls[0][1].length, MIN_NPM_FILES + 1)
  const below = capture(runNpmTests, { read: () => files(MIN_NPM_FILES - 1) })
  assert.equal(below.status, 1)
  assert.equal(below.calls.length, 0)
  assert.match(below.errors[0], new RegExp(`expected >= ${MIN_NPM_FILES}`))
})
