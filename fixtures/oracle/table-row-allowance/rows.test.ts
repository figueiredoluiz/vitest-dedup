import { expect, test } from 'vitest'

test.each([1, 2])('first %i', n => { expect(n).toBeGreaterThan(0) })
test.each([3, 4])('second %i', n => { expect(n).toBeLessThan(5) })
test('stable', () => { expect(1).toBe(1) })
test('stable', () => { expect(2).toBe(2) })
