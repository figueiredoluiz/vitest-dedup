import { test } from 'vitest'

test.extend = () => ({ each: () => () => {} })
