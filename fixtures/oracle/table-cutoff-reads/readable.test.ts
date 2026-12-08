import { describe, expect, test } from 'vitest'

describe.each(['x', 'y'])('%s', needle => {
  test('ax'.replaceAll(needle, 'b'), () => { expect(1).toBe(1) })
})
test.each`value
${1}`('field', ({ value }) => { expect(value).toBe(1) })
test('independent', () => { expect(1).toBe(1) })
test('independent', () => { expect(2).toBe(2) })
