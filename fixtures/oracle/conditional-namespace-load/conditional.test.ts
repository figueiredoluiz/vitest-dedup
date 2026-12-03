import { expect, test } from 'vitest'
import './barrel'

test('conditional namespace left', () => expect(11).toBe(11))
test('conditional namespace right', () => expect(11).toBe(11))
