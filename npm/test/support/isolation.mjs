import { mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { collectFingerprintRecords } from '../../../scripts/check/lib/isolation.mjs'

/** Collect from an owned portable producer through the real production reader. */
export function collected(records) {
  const root = mkdtempSync(join(tmpdir(), 'isolation-records-'))
  try {
    const script = join(root, 'records.cjs')
    writeFileSync(script, `process.stdout.write(${JSON.stringify(records.map(record => JSON.stringify(record)).join('\n'))})`)
    return collectFingerprintRecords(process.execPath, script)
  } finally {
    rmSync(root, { recursive: true, force: true })
  }
}
