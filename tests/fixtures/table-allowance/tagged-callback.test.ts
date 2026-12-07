import { expect, test } from 'vitest'

test.each`value
${1}`('tagged receiver', function () { expect(arguments[0].value).toBe(1) })
test.each`value
${1}`('whole object', row => { expect(row.value).toBe(1) })
test.each`value
${1}`('destructured', ({ value }) => { expect(value).toBe(1) })
test.each([1])('array receiver', function () { expect(arguments[0]).toBe(1) })
test.each`word`('string tag', value => { expect(value).toBe('word') })
test('independent', () => { expect(1).toBe(1) })
test('independent', () => { expect(2).toBe(2) })
