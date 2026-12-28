import { expect, test } from 'vitest'
import { installHooks } from './hooked'
installHooks()
test('direct', () => { expect(1).toBe(1) })
