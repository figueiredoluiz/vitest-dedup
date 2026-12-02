import { expect, test } from 'vitest'
import './empty-export-barrel'

test('empty export left', () => expect(11).toBe(11))
test('empty export right', () => expect(11).toBe(11))
