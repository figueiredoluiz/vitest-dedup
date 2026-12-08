import { describe, expect, test } from 'vitest'

function value() { return 1 }
describe.each([1, 2])('empty a %i', () => {
  test.each([])('absent', () => expect(1).toBe(1))
})
describe.each([3, 4])('empty b %i', () => {
  test.each([])('absent', () => expect(2).toBe(2))
})
describe.each([5, 6])('empty c %i', () => {
  test.each([])('absent', () => expect(3).toBe(3))
})
describe.each([7, 8])('unproved %i', () => {
  test.each`item
${value()}`('unproved', ({ item }) => expect(item).toBe(1))
})
test('independent', () => expect(1).toBe(1))
test('independent', () => expect(2).toBe(2))
