import { describe, expect, test } from 'vitest'

describe.each([1, 2, 3])('outer %i', () => {
  test.each([1, 2])('child %i', value => expect(value).toBe(value))
})
describe.each([1])('later %i', () => {
  test('retained', () => expect(9).toBe(9))
})
test('independent', () => expect(1).toBe(1))
test('independent', () => expect(2).toBe(2))
