import { test } from 'vitest'

test.extend = () => () => {}
export { test as '\0receiver' }
