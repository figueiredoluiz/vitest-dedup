import { describe, expect, test } from 'vitest'

describe.each([1, 2])('outer %i', parent => {
  describe.each([1, 1])('inner %i', () => {
    test('child', { timeout: 1 / ('prefix' + parent) }, () => expect(parent).toBe(parent))
  })
})
test('independent', () => expect(1).toBe(1))
test('independent', () => expect(2).toBe(2))
