import { expect, test } from 'vitest'
import { registerAliased } from './mock-runner'

registerAliased('expanded first')
registerAliased('expanded second')
test('direct first', () => expect(1).toBe(1))
test('direct second', () => expect(1).toBe(1))
