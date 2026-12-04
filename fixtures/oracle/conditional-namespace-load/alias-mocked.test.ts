import { expect, test } from 'vitest'
import './alias-mocked-barrel'

test('alias mock left', () => expect('kept').toBe('kept'))
test('alias mock right', () => expect('kept').toBe('kept'))
