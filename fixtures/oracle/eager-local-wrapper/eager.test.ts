import { expect, test } from 'vitest'
import './eager-barrel'

test('left direct control', () => expect(7).toBe(7))
test('right direct control', () => expect(7).toBe(7))
