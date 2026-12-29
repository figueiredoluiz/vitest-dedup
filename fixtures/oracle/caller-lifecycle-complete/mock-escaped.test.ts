import { beforeEach, expect, test, vi } from 'vitest'
import { install } from './runner'

const mock = vi.fn(() => 7)
const invoke = (callback) => callback()
beforeEach(() => { vi.clearAllMocks() })
install()
test('caller', () => { expect(invoke(mock)).toBe(7) })
