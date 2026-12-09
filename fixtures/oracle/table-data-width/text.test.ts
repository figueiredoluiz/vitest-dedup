import { expect, test } from 'vitest'

const scalar = 'abcdefghijklmnopabcdefghijklmnop'
test.each([
  [[scalar, scalar, scalar, scalar, scalar, scalar, scalar, scalar, scalar, scalar,
    scalar, scalar, scalar, scalar, scalar, scalar, scalar, scalar, scalar, scalar,
    scalar, scalar, scalar, scalar, scalar, scalar, scalar, scalar, scalar, scalar,
    scalar, scalar, scalar, scalar, scalar, scalar, scalar, scalar, scalar, scalar,
    scalar, scalar, scalar, scalar, scalar, scalar, scalar, scalar, scalar, scalar,
    scalar, scalar, scalar, scalar, scalar, scalar, scalar, scalar, scalar, scalar,
    scalar, scalar, scalar, scalar, scalar]],
  [[scalar, scalar, scalar, scalar, scalar, scalar, scalar, scalar, scalar, scalar,
    scalar, scalar, scalar, scalar, scalar, scalar, scalar, scalar, scalar, scalar,
    scalar, scalar, scalar, scalar, scalar, scalar, scalar, scalar, scalar, scalar,
    scalar, scalar, scalar, scalar, scalar, scalar, scalar, scalar, scalar, scalar,
    scalar, scalar, scalar, scalar, scalar, scalar, scalar, scalar, scalar, scalar,
    scalar, scalar, scalar, scalar, scalar, scalar, scalar, scalar, scalar, scalar,
    scalar, scalar, scalar, scalar, scalar, scalar]],
])('row %s', value => expect(value).toBe(value))
test('independent', () => expect(1).toBe(1))
test('independent', () => expect(2).toBe(2))
