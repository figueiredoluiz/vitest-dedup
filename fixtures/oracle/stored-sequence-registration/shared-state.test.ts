import { expect, test } from 'vitest'

let state = 0
const run = (0, test.extend({}))

test('read before write', () => expect(state).toBeLessThan(2))
run('write through builder', () => { state += 1 })
test('read after write', () => expect(state).toBeLessThan(2))

test('independent left', () => expect(3).toBe(3))
test('independent right', () => expect(3).toBe(3))
