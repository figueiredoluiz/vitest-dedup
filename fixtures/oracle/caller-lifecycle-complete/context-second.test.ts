import { expect, test } from 'vitest'
import { before } from './caller-context-runner'

before()
test('same', () => { expect(7).toBe(7) })
