import { expect, test } from 'vitest'
import './eager-plain'

test('plain retained left', () => expect(7).toBe(7))
test('plain retained right', () => expect(7).toBe(7))
