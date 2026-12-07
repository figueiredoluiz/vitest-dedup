import { describe, expect, test } from 'vitest'

const ambient = 1
describe.each([1, 2])('unrelated %i', () => {
  expect(ambient).toBe(1)
  test('ordinary', () => expect(ambient).toBe(1))
})
test.each([1, 2])('first %i', value => expect(value).toBe(1))
test.each([3, 4])('second %i', value => expect(value).toBe(1))
test('independent', () => expect(1).toBe(1))
test('independent', () => expect(2).toBe(2))
