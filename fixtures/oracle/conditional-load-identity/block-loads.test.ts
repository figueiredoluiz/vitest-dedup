import './block-relay'
import './helper'
import './inert-block-relay'
import { expect, test } from 'vitest'

test('block control', () => expect('block').toHaveLength(5))
