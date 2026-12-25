import { expect, test } from 'vitest'
import { register } from './runner'

const values: number[] = []
/** The caller writes a value visible to its test. */
function prepare() {
  values.push(1)
}
prepare()
register('expanded')
test('sees caller setup', () => expect(values).toEqual([1]))
