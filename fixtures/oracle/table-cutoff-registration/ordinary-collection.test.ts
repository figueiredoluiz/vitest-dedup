import { describe, expect, test } from 'vitest'

describe('outer', () => {
  describe('inner', () => {
    test('child', () => expect([0]).toEqual([0]))
  })
})
test('independent', () => expect(1).toBe(1))
test('independent', () => expect(2).toBe(2))
