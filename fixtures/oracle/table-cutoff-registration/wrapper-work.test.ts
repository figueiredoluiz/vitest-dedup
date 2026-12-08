import { expect, test as register } from 'vitest'

register.each([1, 2])('wrapped %i', value => expect(value).toBe(value))!
register('independent', () => expect(1).toBe(1))
register('independent', () => expect(2).toBe(2))
