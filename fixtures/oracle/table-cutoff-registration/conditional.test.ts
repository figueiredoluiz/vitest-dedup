import { describe, expect, test } from 'vitest'

function enabled() { return false }
if (enabled()) {
  for (const item of [1, 2, 3]) {
    describe.each([1, 2, 3])('suite %i', () => {
      test.each([1, 2])('row %i', value => expect(value).toBe(item))
    })
  }
}
test('independent', () => expect(1).toBe(1))
test('independent', () => expect(2).toBe(2))
