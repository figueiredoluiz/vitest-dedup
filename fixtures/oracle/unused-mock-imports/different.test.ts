import { expect, test, vi } from 'vitest'
import { register } from './runner'

register('expanded first')
register('expanded second')
test('direct first', () => expect(vi.fn(() => 1)()).toBe(1))
test('direct second', () => expect(vi.fn(() => 2)()).toBe(2))
