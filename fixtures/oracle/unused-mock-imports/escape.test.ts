import { expect, test, vi } from 'vitest'
import { register } from './runner'

/** An opaque receiver consumer must retain the capability refusal. */
function consume(value: unknown) { return typeof value }
register('expanded first')
register('expanded second')
test('direct first', () => expect(consume(vi)).toBe('object'))
test('direct second', () => expect(consume(vi)).toBe('object'))
