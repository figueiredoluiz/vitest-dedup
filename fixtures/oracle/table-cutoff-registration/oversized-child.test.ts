import { describe, expect, test } from 'vitest'

describe.each([1, 2])('large %i', parent => {
  test.each([1, 2, 3])('first %i', value => expect(value).toBe(parent))
  test.each([1, 2, 3])('second %i', value => expect(value).toBe(parent))
  test.each([1, 2, 3])('third %i', value => expect(value).toBe(parent))
})
describe.each([1, 2])('small %i', value => {
  test('child', () => expect(value).toBe(value))
})
test('independent', () => expect(1).toBe(1))
test('independent', () => expect(2).toBe(2))
