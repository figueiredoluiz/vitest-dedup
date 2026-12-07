import { describe, expect, test } from 'vitest'

function rows() { return [1, 2, 3] }
for (const item of [1, 2, 3]) {
  describe.each([1, 2])('suite %i', () => {
    test.each(rows())('row %i', value => expect(value).toBe(value))
  })
}
test('independent', () => expect(1).toBe(1))
test('independent', () => expect(2).toBe(2))
