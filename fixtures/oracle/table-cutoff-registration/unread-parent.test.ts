import { describe, expect, test } from 'vitest'

function rows() { return [1, 2] }
describe.each([1, 2])('outer %i', () => {
  describe.each(rows())('inner %i', () => {
    test.each([1, 2, 3])('row %i', value => expect(value).toBe(value))
  })
})
test('independent', () => expect(1).toBe(1))
test('independent', () => expect(2).toBe(2))
