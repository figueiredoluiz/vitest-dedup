import { expect, test, vi } from 'vitest'
import { register } from './runner'

register('expanded first')
register('expanded second')
test('direct first', () => expect(vi.fn()).toBeTypeOf('function'))
test('direct second', () => expect(vi.fn()).toBeTypeOf('function'))
