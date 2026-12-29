import { afterAll, beforeEach, describe, expect, test, vi } from 'vitest'

describe('returned reset', () => {
  const mock = vi.fn(() => 7)
  beforeEach(() => mock.mockClear())
  test('body call', () => { expect(mock()).toBe(7); expect(mock).toHaveBeenCalledTimes(1) })
  afterAll(() => { expect(mock).toHaveBeenCalledTimes(2) })
})
describe('discarded reset result', () => {
  const mock = vi.fn(() => 7)
  beforeEach(() => { mock.mockClear() })
  test('body call', () => { expect(mock()).toBe(7); expect(mock).toHaveBeenCalledTimes(1) })
  afterAll(() => { expect(mock).toHaveBeenCalledTimes(1) })
})
