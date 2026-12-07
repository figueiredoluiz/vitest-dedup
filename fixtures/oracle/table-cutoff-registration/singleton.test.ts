import { describe, expect, test } from 'vitest'

describe.each([1])('singleton %i', () => {
  test('child', () => expect(1).toBe(1))
})
test('independent', () => expect(1).toBe(1))
test('independent', () => expect(2).toBe(2))
