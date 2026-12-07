import { describe, expect, test } from 'vitest'

describe.each([1, 1])('completed %i', () => {
  test('child', () => expect(1).toBe(1))
})
describe.each([3, 4])('omitted %i', () => {
  test('child', () => expect(2).toBe(2))
})
test('independent', () => expect(1).toBe(1))
test('independent', () => expect(2).toBe(2))
