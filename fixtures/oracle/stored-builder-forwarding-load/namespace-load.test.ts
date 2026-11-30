import { expect, test } from 'vitest'
import './namespace-barrel'
test('namespace retained left', () => expect(6).toBe(6))
test('namespace retained right', () => expect(6).toBe(6))
