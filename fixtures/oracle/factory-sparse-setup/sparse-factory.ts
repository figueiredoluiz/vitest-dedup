import {expect,test} from 'vitest'

/** Returns a test leaf after evaluating an unused array initializer. */
export function make() {
  const values = [,,,,,,,,,,,,,,,,]
  return {run: () => test('case', () => expect(1).toBe(1))}
}
