import { expect, test as control } from 'vitest'
import { tools } from './alias-tools'

tools.stubGlobal('test', { extend: () => () => {} })
const run = test.extend({})
run('replaced aliased stub builder', () => expect(false).toBe(true))

control('aliased stub left', () => expect(17).toBe(17))
control('aliased stub right', () => expect(17).toBe(17))
