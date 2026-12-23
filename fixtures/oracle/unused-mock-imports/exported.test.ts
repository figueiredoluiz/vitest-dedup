import { expect, test } from 'vitest'
import { register } from './exported-runner'

register('expanded first')
register('expanded second')
test('direct first', () => expect(2 + 2).toBe(4))
test('direct second', () => expect(2 + 2).toBe(4))
