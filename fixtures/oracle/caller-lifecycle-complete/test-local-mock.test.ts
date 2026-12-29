import { expect, test, vi } from 'vitest'
import { install } from './runner'

test('fresh empty mock', () => {
  const mock = vi.fn()
  mock()
  expect(mock).toHaveBeenCalledTimes(1)
})
test('fresh constant mock', () => {
  const mock = vi.fn(() => 7)
  expect(mock()).toBe(7)
  expect(mock).toHaveBeenCalledTimes(1)
})
install()
