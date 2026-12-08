import { describe, expect, test } from 'vitest'

describe.each(['1', '2'])('parent %s', row => {
  JSON.parse(row)
  test.each([1, 2, 3])('child %i', value => expect(value).toBe(value))
})
test('independent', () => expect(1).toBe(1))
test('independent', () => expect(2).toBe(2))
