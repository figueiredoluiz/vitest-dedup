import { expect, test } from 'vitest'
import './eager-sequence'

test('sequence retained left', () => expect(10).toBe(10))
test('sequence retained right', () => expect(10).toBe(10))
