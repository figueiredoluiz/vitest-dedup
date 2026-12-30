import { expect, test } from 'vitest'
import { '\0receiver' as run } from './barrel'

run('imported registration', () => expect(1).toBe(1))
test('direct left', () => expect(2).toBe(2))
test('direct right', () => expect(2).toBe(2))
