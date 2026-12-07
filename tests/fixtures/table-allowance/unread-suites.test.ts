import { describe, expect, test } from 'vitest'

const rows = [1]
rows.push(2)
describe.each(rows)('unread %i', () => {
  test('plain child', () => expect(1).toBe(1))
})
describe.each([1, 2])('outer %i', () => {
  describe.each(rows)('inner %i', () => {
    test('nested child', () => expect(2).toBe(2))
  })
})
test('independent', () => expect(1).toBe(1))
test('independent', () => expect(2).toBe(2))
