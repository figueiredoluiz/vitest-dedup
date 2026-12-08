import { expect, test } from 'vitest'

for (const item of [1]) { break }
test.each([1, 2, 3])('after break %i', value => expect(value).toBe(value))
for (const item of [1]) { continue }
test.each([1, 2, 3])('after continue %i', value => expect(value).toBe(value))
outer: { for (const item of [1]) { break outer } }
test.each([1, 2, 3])('after label %i', value => expect(value).toBe(value))
switch (1) { case 1: break }
test.each([1, 2, 3])('after switch %i', value => expect(value).toBe(value))
for (const parent of [1, 2]) {
  for (const item of [1]) { break }
  test.each([1, 2, 3])('nested %i', value => expect(value).toBe(parent))
}
test('independent', () => expect(1).toBe(1))
test('independent', () => expect(2).toBe(2))
