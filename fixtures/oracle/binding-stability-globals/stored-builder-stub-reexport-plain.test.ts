import { expect, test as control } from 'vitest'
import { tools } from './mock-tools'

tools.stubGlobal('test', { extend: () => () => {} })
const run = test.extend({})
run('replaced plain barrel builder', () => expect(false).toBe(true))

control('plain barrel stub left', () => expect(16).toBe(16))
control('plain barrel stub right', () => expect(16).toBe(16))
