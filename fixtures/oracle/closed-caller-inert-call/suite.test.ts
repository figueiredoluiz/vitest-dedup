import { describe, expect, test } from 'vitest'
import { register } from './runner'

/** Collection evaluates this local declaration without changing the suite. */
function prepare() {}
describe('closed caller', () => {
  prepare()
  register('expanded')
  test('equivalent', () => expect(1).toBe(1))
  test('different', () => expect(2).toBe(2))
})
