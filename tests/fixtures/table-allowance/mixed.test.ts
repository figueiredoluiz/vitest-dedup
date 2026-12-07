import { describe, expect, test } from 'vitest'

const values = [1]
values.push(2)
for (const value of values) {
  test.each([1, 2])('loop %i', row => { expect(row).toBe(value) })
}
function check(row: number) { expect(row).toBe(1) }
test.each([1, 2])('named %i', check)
function readCount() { return 2 }
describe('repeated', { repeats: readCount() }, () => {
  test.each([1, 2])('child %i', row => { expect(row).toBe(1) })
})
test('independent', () => { expect(1).toBe(1) })
test('independent', () => { expect(2).toBe(2) })
