import { expect, test } from 'vitest'

/** Returns a test leaf after evaluating an unused, non-scalar initializer. */
export function make() {
  const captured = 1
  const values = ['setup-seed', () => {}]
  return { run: () => test('case', () => expect(captured).toBe(1)) }
}
