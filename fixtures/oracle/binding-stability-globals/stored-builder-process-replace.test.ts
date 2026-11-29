import { expect, test as control } from 'vitest'
import './process-replace'

const run = test.extend({})
run('replaced through process', () => expect(false).toBe(true))

control('process replace left', () => expect(19).toBe(19))
control('process replace right', () => expect(19).toBe(19))
