import { expect, test } from 'vitest'
import { register } from './runner'

/** A reached inert call must remain distinct from unproved caller setup. */
function prepare() {}
prepare()
register('expanded first')
register('expanded second')
test('direct first', () => expect(1).toBe(1))
test('direct second', () => expect(1).toBe(1))
