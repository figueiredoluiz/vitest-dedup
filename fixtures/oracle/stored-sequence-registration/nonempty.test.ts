import { expect, test } from 'vitest'

const run = (0, test.extend({ level: 1 }))
run('stored with fixture', ({ level }) => expect(level).toBe(1))

test('direct left', () => expect(2).toBe(2))
test('direct right', () => expect(2).toBe(2))
