import { expect, test as control } from 'vitest'
import './function-replace'

const run = test.extend({})
run('replaced by Function', () => expect(false).toBe(true))

control('function replace left', () => expect(18).toBe(18))
control('function replace right', () => expect(18).toBe(18))
