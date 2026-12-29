import { beforeEach, expect, test, vi } from 'vitest'
import { install } from './runner'

const mock = vi.fn(() => { return 7 })
beforeEach(() => { mock.mockClear() })
install()
test('mock first', () => { expect(mock.mock.calls.length).toBe(0); expect(mock()).toBe(7) })
test('mock again', () => { expect(mock.mock.calls.length).toBe(0); expect(mock()).toBe(7) })
