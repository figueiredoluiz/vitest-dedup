import { expect, test } from 'vitest'
import { after } from './caller-context-runner'

after()
test('same', () => { expect(7).toBe(7) })
