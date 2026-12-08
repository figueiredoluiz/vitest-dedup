import { expect, test } from 'vitest'

for (const parent of [1, 2]) {
  for (test.each([1, 2, 3])('header %i', value => expect(value).toBe(parent)); JSON.parse('false');) {}
}
test('independent', () => expect(1).toBe(1))
test('independent', () => expect(2).toBe(2))
