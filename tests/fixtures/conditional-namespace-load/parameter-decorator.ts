import { test } from 'vitest'

if (true) {
  test('selected helper case', () => {
    const decorate = () => {}
    class Example {
      run(@decorate value: string) {
        return value
      }
    }
    return Example
  })
}
