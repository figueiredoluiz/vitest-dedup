import { afterEach, expect, test, vi } from 'vitest'
import { install } from './runner'

const mock = vi.fn(() => 7)
afterEach(() => { vi.resetAllMocks() })
install()
test('mock first', () => {
  expect(mock).toHaveBeenCalledTimes(0)
  expect(mock()).toBe(7)
})
test('mock again', () => {
  expect(mock).toHaveBeenCalledTimes(0)
  expect(mock()).toBe(7)
})
