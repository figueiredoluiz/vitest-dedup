import { expect, test } from 'vitest'
import { run } from './exported-sequence'

run('sequence imported case', () => expect(11).toBe(11))
test('sequence imported left', () => expect(12).toBe(12))
test('sequence imported right', () => expect(12).toBe(12))
