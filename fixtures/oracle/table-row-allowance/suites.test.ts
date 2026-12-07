import { describe, expect, test } from 'vitest'

describe.each([1, 2])('unused %i', () => {
  test.each([])('empty child', () => { expect(0).toBe(0) })
  describe.each([])('empty', () => {
    test('absent', () => { expect(0).toBe(0) })
  })
  for (const value of []) {
    test('absent', () => { expect(value).toBe(0) })
  }
})

describe.each([1, 2])('suite %i', n => {
  test('one', () => { expect(n).toBe(1) })
  test('two', () => { expect(n).toBe(3) })
})
test('independent', () => { expect(1).toBe(1) })
test('independent', () => { expect(2).toBe(2) })
