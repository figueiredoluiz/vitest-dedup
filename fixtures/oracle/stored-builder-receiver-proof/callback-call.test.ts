// The global object keeps the receiver out of sight, so the builder is demoted; it is called only
// while a test runs, when Vitest registers nothing.
import { expect, test } from 'vitest'

void globalThis
const run = test.extend({})

test('outer', () => {
  try {
    run('inner', () => {})
  } catch {}
})
test('direct left', () => expect(2).toBe(2))
test('direct right', () => expect(2).toBe(2))
