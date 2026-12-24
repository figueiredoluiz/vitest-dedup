import { expect, test } from 'vitest'
import { registerValue } from './mock-runner'

registerValue('expanded first', 1)
registerValue('expanded second', 2)
test('direct first', () => expect(1).toBe(1))
test('direct second', () => expect(1).toBe(1))
