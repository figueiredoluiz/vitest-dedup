import { describe, expect, test } from 'vitest'

describe.each([null, null])('selected', () => {
  test('child', () => expect(7).toBe(7))
})
test('independent', () => expect(1).toBe(1))
test('independent', () => expect(2).toBe(2))
