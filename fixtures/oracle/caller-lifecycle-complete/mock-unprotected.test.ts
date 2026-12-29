import { expect, test, vi } from 'vitest'
import { install } from './runner'

const mock = vi.fn(() => 7)
install()
test('first observation', () => { expect(mock).toHaveBeenCalledTimes(0); expect(mock()).toBe(7) })
test('later observation', () => { expect(mock).toHaveBeenCalledTimes(1); expect(mock()).toBe(7) })
