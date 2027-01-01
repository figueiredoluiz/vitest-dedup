import assert from 'node:assert/strict'
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import test from 'node:test'
import { fileURLToPath } from 'node:url'
import { stage } from './duplication-stage.mjs'
import { measurementFloorViolations, SCOPES, THRESHOLDS } from './duplication-scope.mjs'

const text = Array.from({ length: 8 }, (_, i) => `const value${i} = ${i};`).join('\n') + '\n'

function withTree(action) {
  const root = mkdtempSync(join(tmpdir(), 'duplication-inventory-'))
  try {
    const source = join(root, 'source')
    const files = ['src/lib.rs', 'src/tests.rs', 'src/confine/contracts.rs',
      'src/confine/contracts_extra.rs', 'src/other/contracts.rs', 'tests/cli_process.rs',
      'tests/imported_delivery.rs', 'tests/imported_delivery/hooks.rs',
      'tests/imported_delivery/revisions.rs', 'tests/imported_delivery_extra/fixture.rs',
      'tests/other.rs', 'tests/support/git.rs', 'npm/lib/launcher.mjs',
      'npm/test/example.test.mjs', 'npm/test/support/helper.mjs',
      'scripts/check/example.test.mjs', 'scripts/dev/example.test.mjs',
      'scripts/release/example.test.mjs', 'scripts/dev/command.mjs',
      '.github/actions/vitest-dedup/contracts.mjs',
      '.github/actions/vitest-dedup/index.test.mjs',
      'fixtures/intentional.test.mjs', 'examples/intentional.rs',
      'scripts/node_modules/package/ignored.mjs']
    for (const file of files) {
      const path = join(source, file)
      mkdirSync(dirname(path), { recursive: true })
      writeFileSync(path, text)
    }
    action(source, join(root, 'staged'))
  } finally { rmSync(root, { recursive: true, force: true }) }
}

test('the actual staging owner measures all owned tests without changing legacy scope', () => {
  withTree((source, destination) => {
    const { staged, adjacencyJoins, belowMinLines } = stage(destination, source)
    const paths = (id) => [...staged.get(id).keys()].map((path) => path.replaceAll('\\', '/')).sort()
    assert.equal(staged.size, 5)
    assert.deepEqual(paths('rust'), ['src/confine/contracts_extra.rs', 'src/lib.rs', 'src/other/contracts.rs'])
    assert.deepEqual(paths('rust-tests'), ['src/confine/contracts.rs', 'src/tests.rs', 'tests/cli_process.rs',
      'tests/imported_delivery.rs', 'tests/imported_delivery/hooks.rs', 'tests/imported_delivery/revisions.rs'])
    assert.deepEqual(paths('rust-all-tests'), ['src/confine/contracts.rs', 'src/tests.rs', 'tests/cli_process.rs',
      'tests/imported_delivery.rs', 'tests/imported_delivery/hooks.rs', 'tests/imported_delivery/revisions.rs',
      'tests/imported_delivery_extra/fixture.rs', 'tests/other.rs', 'tests/support/git.rs'])
    assert.deepEqual(paths('js'), ['.github/actions/vitest-dedup/contracts.mjs', 'npm/lib/launcher.mjs', 'scripts/dev/command.mjs'])
    assert.deepEqual(paths('js-tests'), ['.github/actions/vitest-dedup/index.test.mjs', 'npm/test/example.test.mjs', 'npm/test/support/helper.mjs',
      'scripts/check/example.test.mjs', 'scripts/dev/example.test.mjs', 'scripts/release/example.test.mjs'])
    assert.equal(adjacencyJoins, 0)
    assert.equal(belowMinLines, 0)
    assert.equal(readFileSync(join(destination, 'rust-all-tests', 'tests', 'other.rs'), 'utf8'), text)
    assert.deepEqual(staged.get('rust-all-tests').get(join('tests', 'other.rs')).lineMap, [1, 2, 3, 4, 5, 6, 7, 8])
  })
})

test('inline test partitions are measured in both test scopes, including source line maps', () => {
  withTree((source, destination) => {
    writeFileSync(join(source, 'src/lib.rs'), `${text}#[cfg(test)]\nmod tests {\n${text}}\n`)
    const { staged } = stage(destination, source)
    const original = staged.get('rust-tests').get(join('src', 'lib.rs'))
    assert.ok(original.lines >= 10)
    assert.equal(original.lineMap[0], 9)
    assert.deepEqual(staged.get('rust-all-tests').get(join('src', 'lib.rs')), original)
  })
})

test('repository confinement contracts belong to both test scopes and never production', () => {
  const destination = mkdtempSync(join(tmpdir(), 'duplication-confinement-'))
  const repository = fileURLToPath(new URL('../../../', import.meta.url))
  const path = join('src', 'confine', 'contracts.rs')
  try {
    const { staged } = stage(destination, repository)
    assert.equal(staged.size, 5)
    assert.equal(staged.get('rust').has(path), false)
    for (const scope of ['rust-tests', 'rust-all-tests']) {
      assert.ok(staged.get(scope).has(path), scope)
      const contents = readFileSync(join(repository, path), 'utf8')
      const lines = contents.split('\n').length - (contents.endsWith('\n') ? 1 : 0)
      assert.equal(readFileSync(join(destination, scope, path), 'utf8'), contents)
      assert.deepEqual(staged.get(scope).get(path).lineMap, Array.from({ length: lines }, (_, index) => index + 1))
    }
  } finally { rmSync(destination, { recursive: true, force: true }) }
})

const scope = { id: 'sample', minFiles: 2, minLines: 10 }
const staged = new Map([['a.rs', { lines: 5 }], ['b.rs', { lines: 5 }]])
const measured = (sources, total = { lines: 10, tokens: 50 }) => ({ sources, total })

test('exact population accepts complete work and rejects equal-count identity substitution', () => {
  assert.deepEqual(measurementFloorViolations(scope, staged, measured({ 'a.rs': {}, 'b.rs': {} })), [])
  const failures = measurementFloorViolations(scope, staged, measured({ 'a.rs': {}, 'unexpected.rs': {} }))
  assert.equal(failures.length, 1)
  assert.match(failures[0], /Unanalyzed: b.rs/)
  assert.match(failures[0], /Unexpected: unexpected.rs/)
})

test('missing work, file/line floors and zero tokens cannot look like clean measurements', () => {
  assert.match(measurementFloorViolations(scope, staged, measured({ 'a.rs': {} }))[0], /1 of 2/)
  const failures = measurementFloorViolations(scope, new Map(), measured({}, { lines: 0, tokens: 0 }))
  assert.equal(failures.length, 3)
  assert.match(failures[0], /staged only 0 file/)
  assert.match(failures[1], /staged only 0 line/)
  assert.match(failures[2], /Zero work/)
})

test('native separators are normalized without accepting a different relative source', () => {
  const files = new Map([['src\\a.rs', { lines: 5 }], ['tests\\b.rs', { lines: 5 }]])
  assert.deepEqual(measurementFloorViolations(scope, files, measured({ './src/a.rs': {}, 'tests/b.rs': {} })), [])
  assert.equal(measurementFloorViolations(scope, files, measured({ 'src/a.rs': {}, 'src\\a.rs': {} })).length, 1)
})

test('new inventory preserves every existing ceiling and adds a separately bounded population', () => {
  assert.deepEqual(THRESHOLDS, { rust: 0, 'rust-tests': 0.83, 'rust-all-tests': 1.30, js: 0.04, 'js-tests': 0.45 })
  assert.equal(SCOPES.length, 5)
  assert.equal(SCOPES.find((entry) => entry.id === 'rust-all-tests').minFiles, 238)
})
