import { expect, test } from 'vitest'

test.each`value
${1}
${2}
${3}`('whole $value', row => expect(row.value).toBe(row.value))
test.each`value
${1}
${2}
${3}`('bound $value', ({ value }) => expect(value).toBe(value))
test('independent', () => expect(1).toBe(1))
test('independent', () => expect(2).toBe(2))
