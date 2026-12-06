import { test, expect } from 'vitest'
import { observed } from './proof'
import { readFileSync } from 'node:fs'

const unchecked = readFileSync(new URL('./unchecked-regex.js', import.meta.url), 'utf8')
expect(() => new Function(unchecked)).toThrow(SyntaxError)

// Collection must check the observations before registering the controls.
expect(observed).toEqual([7, 7, 'function', true, true])

test('operand control', () => expect(observed).toEqual([7, 7, 'function', true, true]))
test('operand control', () => expect(observed).toEqual([7, 7, 'function', true, true]))
