import assert from 'node:assert/strict'
import { readdirSync } from 'node:fs'
import { join } from 'node:path'
import { ALL_RULES } from './fixture-directives.mjs'
import { validateManifestLabels } from './manifest-schema.mjs'
import { validateCaseCounts, validateCaseIdentity, validateCaseOptions } from './recall-case.mjs'
import { validateFalsePositives, validateMatchers, validateMisses } from './recall-matchers.mjs'
import { validateMixedCoverage } from './recall-mixed.mjs'

/** Validate root work floors before interpreting any cases. */
function validateRoot(manifest, failures) {
  assert.equal(manifest.schemaVersion, 1, 'unsupported recall manifest schemaVersion')
  for (const field of [
    'minimumCases',
    'knownMissBaseline',
    'knownFalsePositiveBaseline',
    'minimumRecall',
    'recallDestination',
  ]) {
    if (typeof manifest[field] !== 'number') {
      failures.push(`FAIL manifest: \`${field}\` must be a number`)
    }
  }
}

/** Require both independently labelled behaviors for each rule. */
function validateRoles(roles, failures) {
  for (const rule of [...ALL_RULES].sort()) {
    const seen = roles.get(rule) ?? new Set()
    for (const kind of ['positive', 'negative']) {
      if (!seen.has(kind)) failures.push(`FAIL rule ${rule}: no ${kind} recall case. Every rule needs both -- a precision fix and a deleted rule produce the same silence, and a rule that never fired produces the same success as one that fires correctly`)
    }
  }
}

/** A directory not owned by a manifest case would silently escape measurement. */
function validateDirectories(root, paths, failures) {
  for (const entry of readdirSync(root, { withFileTypes: true })) {
    if (!entry.isDirectory()) continue
    if (!paths.has(entry.name)) {
      failures.push(`FAIL ${join(root, entry.name)}: directory is not referenced by any manifest case, so nothing runs it. Add a case or delete the directory`)
    }
  }
}

/** Validate the measured manifest and every directory before any analyzer invocation. */
export function validateManifest(manifest, failures, root) {
  validateRoot(manifest, failures)
  if (!Array.isArray(manifest.cases)) {
    failures.push('FAIL manifest: `cases` must be an array')
    return
  }
  if (manifest.cases.length < manifest.minimumCases) {
    failures.push(
      `FAIL manifest: ${manifest.cases.length} case(s) declared, floor is ${manifest.minimumCases}. ` +
        `A recall gate with nothing to measure reports perfect recall, which is why the floor is ` +
        `here and why lowering it is a reviewed edit rather than a side effect`,
    )
  }

  const names = new Set(), paths = new Set(), missIds = new Set(), roles = new Map()
  for (const testCase of manifest.cases) {
    const where = validateCaseIdentity(testCase, names, failures)
    validateCaseCounts(testCase, where, failures)
    validateCaseOptions(testCase, where, failures)
    paths.add(String(testCase.path).split('/')[0])
    validateMatchers(testCase, where, failures)
    validateMisses(testCase, { where, missIds }, failures)
    validateFalsePositives(testCase, { where, missIds }, failures)
    const seen = roles.get(testCase.rule) ?? new Set()
    // A `variant` case that asserts nothing but absence is a negative for coverage purposes: the
    // role field records the case's intent, and this records what it actually establishes.
    if (testCase.role === 'positive' || testCase.expectedFindings?.length) seen.add('positive')
    if (testCase.role === 'negative' || testCase.expectedAbsent?.length) seen.add('negative')
    roles.set(testCase.rule, seen)
  }
  validateRoles(roles, failures)
  // Label fields (origin, verdict, classifiedAt) and unknown keys: `lib/manifest-schema.mjs`.
  failures.push(...validateManifestLabels(manifest))

  validateMixedCoverage(manifest, failures)

  // An orphan directory is the unclassified-fixture hazard `check-duplicates-corpus.mjs` closes by
  // failing to parse: a case dropped in here without a manifest entry would simply never run.
  validateDirectories(root, paths, failures)
}
