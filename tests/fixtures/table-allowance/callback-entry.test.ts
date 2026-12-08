import { describe, expect, test } from 'vitest'

describe.for([{ x: 1 }, null])('suite', ({ x }) => {
  test.each([1, 2, 3])('child %i', value => expect(value).toBe(x))
})
test('independent', () => expect(1).toBe(1))
test('independent', () => expect(2).toBe(2))
