import { expect, test } from 'vitest'
import { installScoped } from './scoped-runner'

installScoped()
test('caller first', () => { expect(2).toBe(2) })
test('caller again', () => { expect(2).toBe(2) })
