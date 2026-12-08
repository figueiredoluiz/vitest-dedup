import { describe, expect, test } from 'vitest'

function readRows() { return [1, 2] }
describe.each([1, 2])('outer %i', () => {
  describe.each([1, 2, 3])('middle %i', () => {
    describe.each(readRows())('unknown %i', () => {
      test('blocked', () => expect(1).toBe(1))
    })
  })
})
describe.each([7, 7])('later %i', value => {
  test('retained', () => expect(value).toBe(value))
})
test('independent', () => expect(1).toBe(1))
test('independent', () => expect(2).toBe(2))
