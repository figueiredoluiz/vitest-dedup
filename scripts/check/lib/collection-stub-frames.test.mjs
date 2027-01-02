import assert from 'node:assert/strict'
import test from 'node:test'
import { runInNewContext } from 'node:vm'
import { missingModuleStubs } from './collection-oracle-stubs.mjs'

/** Execute the real generated stub, supplying only the stack the runtime exposes. */
function readsFrom(caller) {
  const [resolver] = missingModuleStubs('C:\\repo\\fixtures')
  const reads = []
  class Stack {
    static stackTraceLimit = 10
    stack = `Error\n at probe (vitest-dedup-stub:named:./owned:1:1)\n at trap (vitest-dedup-stub:named:./owned:2:1)\n at caller (${caller}:4:5)`
  }
  const exports = Object.create(null)
  const context = { Error: Stack, __vite_ssr_exports__: exports,
    __vitestDedupStubRead: (specifier, key) => reads.push(`${specifier}#${key}`) }
  runInNewContext(resolver.load('\0vitest-dedup-stub:named:./owned'), context)
  assert.equal(exports.then, undefined)
  assert.equal(Stack.stackTraceLimit, 10, 'temporary stack-depth changes are restored')
  return reads
}

for (const path of ['C:/repo/fixtures/case.test.ts', 'C:\\repo\\fixtures\\case.test.ts',
  'C:\\repo\\fixtures\\node_modules\\owned\\index.js']) {
  test(`a fixture or owned stand-in then-read is observed from ${path}`, () => {
    assert.deepEqual(readsFrom(path), ['./owned#then'])
  })
}

for (const path of ['C:/elsewhere/case.test.ts', 'C:/repo/fixtures-sibling/case.test.ts',
  'C:\\repo\\fixtures\\node_modules\\vite\\runner.js',
  'C:\\repo\\fixtures\\node_modules\\vitest\\runner.js',
  'C:\\repo\\fixtures\\node_modules\\@vitest\\runner\\index.js']) {
  test(`a runtime or outside then-read is not charged to collection from ${path}`, () => {
    assert.deepEqual(readsFrom(path), [])
  })
}
