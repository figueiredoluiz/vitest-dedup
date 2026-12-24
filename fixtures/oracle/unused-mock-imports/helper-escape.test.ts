import { expect, test } from 'vitest'
import { register } from './escaped-mock-runner'

register('expanded first')
register('expanded second')
test('direct first', () => expect(1).toBe(1))
test('direct second', () => expect(1).toBe(1))
