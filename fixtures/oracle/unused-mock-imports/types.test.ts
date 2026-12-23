import { expect, test, vitest as tools } from 'vitest'
import { register } from './runner'
type Mocking = typeof tools
register('expanded first')
register('expanded second')
test('direct first', () => expect(2 + 2).toBe(4))
test('direct second', () => expect(2 + 2).toBe(4))
