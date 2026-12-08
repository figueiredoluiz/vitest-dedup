import { describe, expect, test } from 'vitest'

function one() { return 1 }

describe.each([one()])('%i', () => {
  test('child', () => { expect(1).toBe(1) })
})
test('independent', () => { expect(1).toBe(1) })
test('independent', () => { expect(2).toBe(2) })
