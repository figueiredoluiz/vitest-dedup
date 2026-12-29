import { expect, test } from 'vitest'

test.each([1])         ('plain', () => expect(1).toBe(1))
test.each([2]) /* ( */ ('block', () => expect(2).toBe(2))
test.each([3]) // (
  ('line', () => expect(3).toBe(3))
test.each`value
${4}` /* ( */ ('tagged', ({ value }) => expect(value).toBe(4))
test.each([5])<{ read: () => number }> /* ( */ ('typed', () => expect(5).toBe(5))
test.each([6]) /* before ( */ ?. /* after ( */ ('optional', () => expect(0).toBeLessThan(6))

test('direct left', () => expect(6).toBe(6))
test('direct right', () => expect(6).toBe(6))
