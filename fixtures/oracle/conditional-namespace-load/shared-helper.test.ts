import { expect, test } from 'vitest'
import './barrel'
import './second-barrel'

test('shared helper left', () => expect(11).toBe(11))
test('shared helper right', () => expect(11).toBe(11))
