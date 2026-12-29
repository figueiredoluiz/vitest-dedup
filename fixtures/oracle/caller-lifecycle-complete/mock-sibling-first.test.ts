import { afterEach, beforeEach, describe, expect, test, vi } from 'vitest'
import { install } from './runner'
const mock = vi.fn(() => 7)
install()
describe('producer', () => {
  beforeEach(() => { mock.mockClear() })
  test('leaves history', () => { mock(); expect(mock).toHaveBeenCalledTimes(1) })
})
describe('consumer', () => {
  afterEach(() => { mock.mockClear() })
  test('first', () => { expect(mock).toHaveBeenCalledTimes(1); mock() })
  test('later', () => { expect(mock).toHaveBeenCalledTimes(0); mock() })
})
