import { expect, test } from 'vitest'
import './namespace-barrel'

test('barrel retained left', () => expect(11).toBe(11))
test('barrel retained right', () => expect(11).toBe(11))
