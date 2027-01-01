import assert from 'node:assert/strict'
import test from 'node:test'
import { CONTEXT_FIELDS, FIELDS, PHASE, SCHEMA_VERSION, validateMemoryRecord, workPerformedProblems, selectMemoryRecord } from './memory-record.mjs'
import { excludedFigures } from './excluded-share.mjs'

test('the memory work floor accepts its exact file count and rejects its lower neighbour', () => {
  const pinned = { tests: 2, analyzedFiles: 7 }
  const record = { testsAnalyzed: 2, filesAnalyzed: 7, retainedBytes: 1 }
  assert.deepEqual(workPerformedProblems(record, pinned, 'owned'), [])
  assert.match(workPerformedProblems({ ...record, filesAnalyzed: 6 }, pinned, 'owned').join('\n'), /Discovery/)
  assert.deepEqual(workPerformedProblems({ ...record, filesAnalyzed: 8 }, pinned, 'owned'), [])
})

test('null stream entries do not become memory records or hide their exact population', () => {
  const memory = { type: 'memory', phase: PHASE }
  assert.equal(selectMemoryRecord([null, memory, { type: 'summary' }]), memory)
  assert.throws(() => selectMemoryRecord([null]), /emitted no/)
  assert.throws(() => selectMemoryRecord([memory, null, memory]), /emitted 2 memory records/)
})

test('excluded tests may equal the analyzed population but cannot exceed it', () => {
  const summary = {
    testsAnalyzed: 2, filesAnalyzed: 1,
    exclusions: { tests: 2, files: 1, reasons: [{ reason: 'owned', files: 1, tests: 2 }] },
  }
  assert.equal(excludedFigures(summary).tests, 2)
  assert.throws(() => excludedFigures({ ...summary, exclusions: { ...summary.exclusions, tests: 3 } }), /3 test\(s\) excluded out of 2 analyzed/)
})

test('bytes per test truncates a fractional quotient without rounding or ceiling', () => {
  const fields = Object.fromEntries(FIELDS.map(name => [name, 0]))
  fields.body = 5
  const record = {
    type: 'memory', schemaVersion: SCHEMA_VERSION, phase: PHASE,
    testsAnalyzed: 2, declarationsRetained: 2, filesAnalyzed: 1,
    retainedBytes: 5, bytesPerTest: 2, fields,
    contextFields: Object.fromEntries(CONTEXT_FIELDS.map(name => [name, 0])),
    sharedTextAttribution: 'proportional: owned boundary', peakRssBytes: null,
    peakRssNotice: 'Native peak unavailable in this owned boundary input',
  }
  assert.deepEqual(validateMemoryRecord(record), [])
  record.bytesPerTest = 3
  assert.ok(validateMemoryRecord(record).some(problem => problem.includes('bytesPerTest')))
})
