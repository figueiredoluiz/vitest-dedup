import { expect, test } from 'vitest'
import './dependency-mocked-barrel'

test('dependency mock left', () => expect('direct').toBe('direct'))
test('dependency mock right', () => expect('direct').toBe('direct'))
