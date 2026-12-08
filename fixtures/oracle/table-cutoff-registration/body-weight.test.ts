import { expect, test } from 'vitest'

let shared = 0
test.each([1, 2, 3])('reader %i', () => expect(shared).toBe(0))
test('writer', () => { shared = 1; expect(shared).toBe(1) })
test('independent', () => expect(1).toBe(1))
test('independent', () => expect(2).toBe(2))
