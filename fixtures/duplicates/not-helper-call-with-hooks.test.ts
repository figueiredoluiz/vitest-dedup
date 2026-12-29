// Two twin suites each call a helper that registers a `beforeEach` and a test. The hook
// governs every test in its own suite. Shared AST ownership places the reached callback
// into that suite before reading the lexical cell and composing the comparison context.
// Both invocations write the same primitive value, so the two reading tests are redundant.
// Changing the helper to accumulate ready instead must retain order-dependent uncertainty.
// @vitest-dedup:extracted 2
// @vitest-dedup:expect rule=duplicate-test verdict=redundant severity=error
// Each invocation contributes its own test at the shared template declaration.
// @vitest-dedup:participant L20 "a > reads"
// @vitest-dedup:participant L20 "b > reads"
import { describe, test, expect, beforeEach } from 'vitest'

let ready = 0

/** Registers the suite's `beforeEach` and its reading test, titled from the call's label. */
function install(label: string) {
  beforeEach(() => {
    ready = 1
  })
  test(`${label}`, () => {
    expect(ready).toBe(1)
  })
}

describe('a', () => {
  install('reads')
})

describe('b', () => {
  install('reads')
})
