import { describe, expect, test } from 'vitest'

describe.each([1, 2, 3])('parent %i', parent => {
  describe.each`value
${1}
${2}`('child $value', ({ value }) => {
    test('row', () => expect(value).toBe(parent))
  })
})
test('independent', () => expect(1).toBe(1))
test('independent', () => expect(2).toBe(2))
