import { expect, test } from 'vitest'

function readRow() { return 1 }
for (const item of [readRow(), 2]) {
  test.each([1, 2, 3])('loop %i', value => expect(value).toBe(item))
}
[readRow(), 2].forEach(item => {
  test.each([1, 2, 3])('foreach %i', value => expect(value).toBe(item))
});
[readRow(), 2].map(item => {
  test.each([1, 2, 3])('map %i', value => expect(value).toBe(item))
})
test('independent', () => expect(1).toBe(1))
test('independent', () => expect(2).toBe(2))
