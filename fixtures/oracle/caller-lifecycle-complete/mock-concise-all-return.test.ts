import { beforeAll, beforeEach, expect, test, vi } from 'vitest'
import { install } from './runner'

const mock = vi.fn(() => 7)
beforeAll(() => mock.mockClear())
beforeEach(() => { vi.clearAllMocks() })
install()
test('mock first', () => { expect(mock).toHaveBeenCalledTimes(0); expect(mock()).toBe(7) })
test('mock again', () => { expect(mock).toHaveBeenCalledTimes(0); expect(mock()).toBe(7) })
