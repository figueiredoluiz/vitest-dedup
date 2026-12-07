import { expect, test } from 'vitest'

function one() { return 1 }

test.each`value
${one()}`('field', ({ value }) => { expect(value).toBe(1) })
test('independent', () => { expect(1).toBe(1) })
test('independent', () => { expect(2).toBe(2) })
