import { expect, test } from 'vitest'
import { label } from './safe-dep'
import './dependency-barrel'

test('dependency namespace left', () => expect(label).toBe('ok'))
test('dependency namespace right', () => expect(label).toBe('ok'))
