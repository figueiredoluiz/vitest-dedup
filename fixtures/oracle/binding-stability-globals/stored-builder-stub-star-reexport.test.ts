import { expect, test as control } from 'vitest'
import { vi as tools } from './star-tools'

tools.stubGlobal('test', { extend: () => () => {} })
const run = (0, test.extend({}))
run('replaced star barrel builder', () => expect(false).toBe(true))

control('star barrel stub left', () => expect(17).toBe(17))
control('star barrel stub right', () => expect(17).toBe(17))
