import { describe, expect, test } from 'vitest'

describe.each(['x', ''])('%s', needle => {
  test('ax'.replaceAll(needle, 'b'), () => { expect(1).toBe(1) })
})
test('independent', () => { expect(1).toBe(1) })
test('independent', () => { expect(2).toBe(2) })
