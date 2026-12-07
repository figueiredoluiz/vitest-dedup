import { describe, expect, test } from 'vitest'

function readRows() { return [1, 2] }
describe.each([1, 2])('known %i', () => {
  describe.each(readRows())('unknown %i', () => {
    test('child', () => expect(3).toBe(3))
  })
})
test('independent', () => expect(1).toBe(1))
test('independent', () => expect(2).toBe(2))
