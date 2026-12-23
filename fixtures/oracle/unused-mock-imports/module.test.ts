import { expect, test, vi } from 'vitest'
import { register } from './runner'

vi.mock('./subject', () => ({ value: 1 }))
register('expanded first')
register('expanded second')
test('direct first', () => expect(1).toBe(1))
test('direct second', () => expect(1).toBe(1))
