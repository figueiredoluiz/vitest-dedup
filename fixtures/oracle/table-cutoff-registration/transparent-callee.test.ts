import { expect, test } from 'vitest'

test.each([1, 2])!('row %i', value => expect(value).toBe(value))
test('independent', () => expect(1).toBe(1))
test('independent', () => expect(2).toBe(2))
