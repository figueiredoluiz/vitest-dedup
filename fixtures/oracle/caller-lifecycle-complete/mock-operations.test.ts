import { expect, test, vi } from 'vitest'

test('explicit global clear preserves implementation', () => {
  const mock = vi.fn(() => 7)
  mock()
  expect(mock).toHaveBeenCalledTimes(1)
  vi.clearAllMocks()
  expect(mock).toHaveBeenCalledTimes(0)
  expect(mock()).toBe(7)
})

test('explicit global reset preserves original implementation', () => {
  const mock = vi.fn(() => 7)
  mock()
  vi.resetAllMocks()
  expect(mock).toHaveBeenCalledTimes(0)
  expect(mock()).toBe(7)
})

test('global restoration leaves standalone history', () => {
  const mock = vi.fn(() => 7)
  mock()
  vi.restoreAllMocks()
  expect(mock).toHaveBeenCalledTimes(1)
  expect(mock()).toBe(7)
})

test('instance restoration resets standalone history', () => {
  const mock = vi.fn(() => 7)
  mock()
  mock.mockRestore()
  expect(mock).toHaveBeenCalledTimes(0)
  expect(mock()).toBe(7)
})
