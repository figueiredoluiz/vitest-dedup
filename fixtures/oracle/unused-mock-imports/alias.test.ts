import { expect, test, vitest as tools } from 'vitest'
import { register } from './runner'

register('expanded first')
register('expanded second')
test('direct first', () => { const copy = tools; expect(copy.fn()).toBeTypeOf('function') })
test('direct second', () => { const copy = tools; expect(copy.fn()).toBeTypeOf('function') })
