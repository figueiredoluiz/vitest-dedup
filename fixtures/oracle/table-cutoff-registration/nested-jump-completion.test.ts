import { expect, test } from 'vitest'

try {
  for (const parent of [1, 2]) {
    test('before nested loop', () => expect(parent).toBe(parent))
    for (const { value } of [null]) { break }
  }
} catch {}
test('independent', () => expect(1).toBe(1))
test('independent', () => expect(2).toBe(2))
