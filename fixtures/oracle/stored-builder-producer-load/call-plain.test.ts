import { expect, test } from 'vitest'
import { later } from './deferred-plain'

later()
test('plain called left', () => expect(8).toBe(8))
test('plain called right', () => expect(8).toBe(8))
