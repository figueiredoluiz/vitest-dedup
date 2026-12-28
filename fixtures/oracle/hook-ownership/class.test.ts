import { beforeEach, describe, expect, test } from 'vitest'

class Installer {
  setup = beforeEach(context => { expect(context.task.name).toBe('inside') })
}
describe('owner', () => {
  new Installer()
  test('inside', () => { expect(1).toBe(1) })
})
test('outside', () => { expect(2).toBe(2) })
