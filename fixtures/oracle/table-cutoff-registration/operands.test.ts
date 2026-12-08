import { describe, expect, test } from 'vitest'

function makeTitle(row) { return `row ${row}` }
describe.each([1, 2])('suite %i', row => {
  test.each([1, 2])(makeTitle(row), value => expect(value).toBe(row))
})
test('independent', () => expect(1).toBe(1))
test('independent', () => expect(2).toBe(2))
