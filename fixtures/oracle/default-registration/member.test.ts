import { expect, test } from 'vitest'
import chosen from './member-value'

chosen('default member left', () => expect(7).toBe(7))
chosen('default member right', () => expect(8).toBe(8))
test('default member direct left', () => expect(9).toBe(9))
test('default member direct right', () => expect(9).toBe(9))
