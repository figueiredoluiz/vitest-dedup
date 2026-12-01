import { expect, test, vi } from 'vitest'
import { value } from './dep'

const first = vi
const second = first
const last = second
last.unmock('./dep')
second.unmock('./dep')
last.unmock('./dep')

test('reads the value', () => expect(value).toBe(4))
test('reads the same value', () => expect(value).toBe(4))
test('reads its double', () => expect(value * 2).toBe(8))
