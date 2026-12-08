import { expect, test } from 'vitest'

for (const item of ['1', '2']) {
  test.each([1, 2, 3])('child %i', value => expect(value).toBe(item))
  JSON.parse(item)
}
test('independent', () => expect(1).toBe(1))
test('independent', () => expect(2).toBe(2))
