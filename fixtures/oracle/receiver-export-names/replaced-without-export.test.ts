import { expect, test } from 'vitest'
import './replace-extend-only'

const run = test.extend({})
run('imported registration', () => expect(1).toBe(1))
test('direct left', () => expect(2).toBe(2))
test('direct right', () => expect(2).toBe(2))
