import { expect, test } from 'vitest'

for (const { x } of [{ x: 1 }, null]) {
  test.each([1, 2, 3])('row %i', value => expect(value).toBe(x))
}
test('independent', () => expect(1).toBe(1))
test('independent', () => expect(2).toBe(2))
