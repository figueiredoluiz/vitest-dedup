import { beforeEach, expect, test, vi } from 'vitest'
import { install } from './runner'

let value = 0
beforeEach(() => { value = 7 })
test('fresh empty mock', () => {
  const mock = vi.fn()
  mock()
  expect(mock).toHaveBeenCalledTimes(1)
  expect(value).toBe(7)
})
test('fresh constant mock', () => {
  const mock = vi.fn(() => 7)
  expect(mock()).toBe(7)
  expect(mock).toHaveBeenCalledTimes(1)
  expect(value).toBe(7)
})
install()
