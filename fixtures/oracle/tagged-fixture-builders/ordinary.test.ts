import { expect, test } from 'vitest'
import './replace-extend'

const each = test.each`value
${1}`
each('ordinary row', ({ value }) => expect(value).toBe(1))

test('direct left', () => expect(2).toBe(2))
test('direct right', () => expect(2).toBe(2))
