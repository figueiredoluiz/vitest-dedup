import { describe, expect, test } from 'vitest'

describe.each`value
${1}
${1}`('own %O', ({ value }) => {
  test('child', () => expect(value).toBe(1))
})
describe.each([1, 1])('healthy %i', value => {
  test('retained', () => expect(value).toBe(1))
})
test('independent', () => expect(1).toBe(1))
test('independent', () => expect(2).toBe(2))
