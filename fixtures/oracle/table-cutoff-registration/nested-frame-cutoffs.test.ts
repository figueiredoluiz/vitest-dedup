import { describe, expect, test } from 'vitest'

describe.each([1, 2, 3])('outer %i', () => {
  describe.each([1, 2, 3])('inner %i', () => {
    test('first', () => expect(1).toBe(1))
    test('second', () => expect(2).toBe(2))
  })
})
describe.each([1, 1])('healthy %i', () => {
  test('child', () => expect(3).toBe(3))
})
test('independent', () => expect(1).toBe(1))
test('independent', () => expect(2).toBe(2))
