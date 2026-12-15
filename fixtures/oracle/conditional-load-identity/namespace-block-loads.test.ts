import './conditional-block-barrel'
import './helper'
import { expect, test } from 'vitest'

test('namespace block control', () => expect('namespace').toHaveLength(9))
