import { expect, test } from 'vitest'

test.each`value
${1}
${2}
${3}`('row $value', ({ hasOwnProperty: own }) => { expect(own).toBe(own) })
test('independent', () => expect(1).toBe(1))
test('independent', () => expect(2).toBe(2))
