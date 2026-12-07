import { describe, expect, test } from 'vitest'

describe.each([1, 2])('suite %i', () => {
  test.each`value
${1}
${2}
${3}x`('row $value', ({ value }) => expect(value).toBe(value))
})
test('independent', () => expect(1).toBe(1))
test('independent', () => expect(2).toBe(2))
