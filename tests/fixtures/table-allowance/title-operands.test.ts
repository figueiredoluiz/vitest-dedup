import { describe, expect, test } from 'vitest'

function makeTitle() { return 'helper' }
describe.each(['red', 'blue'])('%s', label => {
  const alias = label
  test(`${label} ${makeTitle()}`, () => expect(1).toBe(1))
  test(`${makeTitle()} ${label}`, () => expect(2).toBe(2))
  test(`${label} ${alias}`, () => expect(3).toBe(3))
  test(label.replaceAll('x', makeTitle()), () => expect(4).toBe(4))
  test(`${[label, makeTitle()]}`, () => expect(5).toBe(5))
  test(`${{ value: label, text: makeTitle() }}`, () => expect(6).toBe(6))
  test(typeof label, () => expect(7).toBe(7))
})
test('independent', () => expect(1).toBe(1))
test('independent', () => expect(2).toBe(2))
