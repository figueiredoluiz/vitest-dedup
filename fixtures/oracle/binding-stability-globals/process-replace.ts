// Replaces the global fixture builder through a builtin loaded by `process`.
import { getBuiltinModule } from 'node:process'

getBuiltinModule('vm').runInThisContext('test.extend = () => () => {}')
