import { beforeEach, expect, test, vi } from 'vitest'
import { register } from './runner'

beforeEach(() => vi.fn())
register('expanded first')
register('expanded second')
test('direct first', () => expect(1).toBe(1))
test('direct second', () => expect(1).toBe(1))
