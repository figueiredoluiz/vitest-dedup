import { beforeEach, describe, expect, test } from 'vitest'

let value = 0
describe.each([1, 2])('suite %i', () => {
  beforeEach(() => { value = 1 })
  beforeEach(() => { value = 1 })
  test('observes', () => expect(value).toBe(1))
})
test('independent', () => expect(1).toBe(1))
test('independent', () => expect(2).toBe(2))
