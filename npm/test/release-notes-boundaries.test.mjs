import assert from 'node:assert/strict'
import test from 'node:test'
import { MAX_NOTES_LENGTH, renderSection, upsertSection } from '../../scripts/release/release-comparison.mjs'

/** Independently named case outcomes expose both sides of the twenty-case display cap. */
function report(count) {
  const tally = { retained: 0, 'newly-satisfied': 0, corrected: 0, regressed: count, 'new-forbidden': 0, 'still-unmet': 0, unavailable: 0 }
  return {
    totals: { detector: tally, labelChanged: tally, newUnclaimed: 0, goneUnclaimed: 0, extractionRegressed: 0 },
    unavailableCases: 0, labelChangedCases: [],
    cases: Array.from({ length: count }, (_, n) => ({ name: `owned-${n}`, pending: null, labelChange: null, newUnclaimed: [], extraction: 'retained', expectations: [{ class: 'regressed' }] })),
  }
}

test('the release report prints exactly twenty cases and names the first omitted neighbour', () => {
  for (const count of [19, 20, 21]) {
    const section = renderSection({ comparison: report(count), version: '0.6.0', previousTag: 'v0.5.1', cases: count })
    assert.equal((section.match(/^- `owned-/gm) ?? []).length, Math.min(count, 20))
    assert.match(section, new RegExp(`owned-${Math.min(count, 20) - 1}\\x60`))
    assert.equal(section.includes('and 1 more, in the artifact'), count === 21)
    assert.equal(section.includes('`owned-20`'), false)
  }
})

test('notes at the exact UTF-16 size limit fit and the next code unit triggers truncation', () => {
  const section = renderSection({ comparison: null, version: '0.1.0', previousTag: null, cases: 0 })
  const budget = MAX_NOTES_LENGTH - section.trim().length - 3
  const notes = '😀'.repeat(Math.floor(budget / 2)) + (budget % 2 ? 'x' : '')
  const exact = upsertSection(notes, section)
  assert.equal(exact.length, MAX_NOTES_LENGTH)
  assert.ok(exact.startsWith(notes))
  assert.equal(exact.includes('cut to fit'), false)
  const over = upsertSection(notes + 'x', section)
  assert.equal(over.length, MAX_NOTES_LENGTH)
  assert.ok(over.includes('cut to fit'))
  assert.equal(upsertSection(over, section), over)
})
