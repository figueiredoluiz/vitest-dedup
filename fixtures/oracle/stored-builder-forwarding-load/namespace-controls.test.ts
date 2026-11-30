import { expect, test } from 'vitest'
import './namespace-pure-barrel'
import './namespace-type-barrel'
import './namespace-erased-type-barrel'
import { fixture } from './namespace-elided-barrel'
import { type fixture as Shape } from './namespace-elided-barrel'
import './automatic/bridge'
test('namespace without module-load registration', () => expect(7).toBe(7))
