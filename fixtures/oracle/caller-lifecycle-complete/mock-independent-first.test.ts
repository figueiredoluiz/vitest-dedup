import { afterEach, beforeEach, describe, expect, test, vi } from 'vitest'
import { install } from './runner'
const mock = vi.fn(() => 7)
const other = vi.fn(() => 7)
install()
describe('producer', () => {
  beforeEach(() => { other.mockClear() })
  test('leaves unrelated history', () => { other(); expect(other).toHaveBeenCalledTimes(1) })
})
describe('consumer', () => {
  afterEach(() => { mock.mockClear() })
  test('first', () => { expect(mock).toHaveBeenCalledTimes(0); mock() })
  test('later', () => { expect(mock).toHaveBeenCalledTimes(0); mock() })
})
