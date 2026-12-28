import { expect, test } from 'vitest'
import { installHooks } from './runner'
installHooks()
test('direct', () => { expect(1).toBe(1) })
