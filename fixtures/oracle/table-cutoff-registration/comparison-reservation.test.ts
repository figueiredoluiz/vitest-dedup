import { describe, expect, test } from 'vitest'

describe.each([1, 2])('outer %i', () =>
  describe.each([1, 2, 3])('inner %i', () => {
    test('child', () => expect(7).toBe(7))
  }))
describe.each([1, 1])('healthy %i', () => {
  test('retained', () => expect(9).toBe(9))
})
test('independent', () => expect(1).toBe(1))
test('independent', () => expect(2).toBe(2))
