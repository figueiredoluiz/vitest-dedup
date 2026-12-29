import { beforeEach, expect, test } from 'vitest'
import { install } from './runner'

let calls = 0
const vi = { clearAllMocks() { calls += 1 } }
beforeEach(() => { vi.clearAllMocks() })
install()
test('caller', () => { expect(calls).toBeGreaterThan(0) })
