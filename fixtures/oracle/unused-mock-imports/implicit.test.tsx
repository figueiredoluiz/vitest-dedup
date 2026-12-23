/** @jsxRuntime classic @jsx tools.resetModules */
import { expect, test, vi as tools } from 'vitest'
import { register } from './runner'
const view = <span />

register('expanded first')
register('expanded second')
test('direct first', () => expect(2 + 2).toBe(4))
test('direct second', () => expect(2 + 2).toBe(4))
