import { describe, expect, test } from 'vitest'

function makeTitle() { return 'helper' }
describe.each(['red', 'blue', 'green'])('outer %s', label => {
  const alias = label
  test(makeTitle(), () => { expect(1).toBe(1) })
  test(alias, () => { expect(1).toBe(2) })
  test('fixed', () => { expect(1).toBe(3) })
})
test('independent', () => { expect(1).toBe(1) })
test('independent', () => { expect(2).toBe(2) })
