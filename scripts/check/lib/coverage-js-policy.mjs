// The enumerated suite measured 98.21% across 84 applicable modules (1,427 tests).
// Guard the reached target while keeping every explicitly unmeasured module visible.
export const JS_TOTAL = 98
export const JS_MIN_TESTS = 1_144 // At least 80% of the measured 1,429-test population.

export const JS_MODULES = {
  'scripts/check/lib/duplication-scope.mjs': 98,
  'scripts/check/lib/duplication-stage.mjs': 85,
  'scripts/check/lib/duplication-measure.mjs': 95,
  'scripts/check/check-fixture-smoke.mjs': 100,
  'scripts/check/lib/recall-case.mjs': 100,
  'scripts/check/lib/recall-manifest.mjs': 100,
  'scripts/check/lib/recall-matchers.mjs': 100,
  'scripts/check/lib/recall-mixed.mjs': 100,
  'scripts/check/lib/test-summary.mjs': 100,
  // Importable child-process adapters retain their real CLI entry points.
  'scripts/check/run-action-tests.mjs': 96,
  'scripts/check/run-npm-tests.mjs': 96,
  'scripts/release/check-npm-trusted-publishing.mjs': 100,
  'scripts/release/check-release-version.mjs': 100,
  'scripts/check/check-coverage.mjs': 89,
  'scripts/check/lib/coverage-rust-policy.mjs': 100,
  'scripts/check/lib/coverage-js-policy.mjs': 100,
  'scripts/dev/verify.mjs': 100,
  'scripts/dev/windows-context.mjs': 100,
  // The rest is the entry point.
  'scripts/dev/cargo-tests.mjs': 96,
  // The rest of each is the entry point and the subprocess calls a real run makes.
  'scripts/dev/probe.mjs': 96,
  'scripts/dev/revert-proof.mjs': 97,
  'scripts/dev/proof-command.mjs': 95,
  'scripts/dev/route-variants.mjs': 95,
  'scripts/check/lib/coverage-platform.mjs': 100,
  'scripts/check/lib/coverage-floor.mjs': 100,
  'scripts/check/lib/coverage-format.mjs': 100,
  'scripts/check/lib/coverage-rust-grade.mjs': 100,
  'scripts/check/lib/coverage-js-run.mjs': 100,
  'scripts/check/lib/coverage-js-lcov.mjs': 100,
  'scripts/check/lib/coverage-js-report.mjs': 100,
  'scripts/check/lib/coverage-js-summary.mjs': 100,
  'scripts/check/lib/coverage-rust-report.mjs': 100,
  'scripts/check/lib/coverage-rust-run.mjs': 100,
  'scripts/check/lib/coverage-rust-process.mjs': 100,
  'scripts/check/lib/oracle-vitest-cache.mjs': 100,
  // Action pin gate measured 67/67 lines with owned YAML cases.
  'scripts/check/check-action-pins.mjs': 100,
  'scripts/check/check-docstrings.mjs': 100,
  // Owned directive and real fingerprint-index controls measure both halves directly.
  'scripts/check/lib/fixture-directives.mjs': 98,
  'scripts/check/lib/isolation.mjs': 98,
  '.github/actions/vitest-dedup/index.js': 97,
  '.github/actions/vitest-dedup/contracts.mjs': 97,
  '.github/actions/vitest-dedup/tool-runner.mjs': 97,
  '.github/actions/vitest-dedup/install-release.mjs': 97,
  '.github/actions/vitest-dedup/annotations.mjs': 100,
  'npm/lib/launcher.mjs': 100,
  'npm/bin/vitest-dedup.js': 100,
  'npm/lib/targets.mjs': 100,
  // Child-process controls measure orchestration and result grading; live measurement is a
  // separate gate. Keep the remaining unobserved branches inside this coverage denominator.
  'scripts/check/check-memory-scaling.mjs': 98,
  'scripts/check/check-memory.mjs': 78,
  // The documentation-accuracy gate. Unlike the two memory gates above it is a pure reader --
  // no binary, no corpus, no spawn -- so its own suite reaches nearly all of it, and the
  // floor is correspondingly high rather than honestly low.
  'scripts/check/check-doc-accuracy.mjs': 98,
  'scripts/check/check-mutation-score.mjs': 98,
  // Both modules arrived in the public-repository tree with dedicated suites but no coverage
  // policy entry. The secret scanner's suite was also omitted from this enumerated run. Register
  // the measured floors rather than leaving every unrelated change behind a red completeness gate.
  'scripts/check/check-secret-scan.mjs': 84,
  // Collection controls execute owned child processes and load generated configuration.
  'scripts/check/lib/collection-oracle.mjs': 94,
  'scripts/check/lib/collection-oracle-stubs.mjs': 100,
  'scripts/check/lib/hooks-differential.mjs': 100,
  'scripts/check/lib/title-cases.mjs': 100,
  'scripts/check/lib/oracle-cases.mjs': 100,
  'scripts/check/lib/next-duplicates.mjs': 100,
  'scripts/check/lib/external-corpus-retention.mjs': 98,
  // The attribution-leak gate. A pure reader like the two above, and the floor is 100 because this
  // one has a trap worth recording: its name sweep only runs where the untracked benchmark manifest
  // is on disk, so the first floor here was measured at 88.6% on a machine that HAD the manifest and
  // CI -- which does not -- reached 84.2% and failed. The number was real and its scope was not
  // checked. The fix was not a lower floor but a test that builds a manifest in a temporary root, so
  // both branches are driven wherever the suite runs and the two environments agree.
  // The runtime oracle. Its suite drives every judgment through an injected run; what stays
  // uncovered is the real spawn and its report read, exercised by the gate itself in
  // `npm run check` — the same shape the collection oracle's floor absorbs.
  'scripts/check/check-behavior-runtime.mjs': 98,
  'scripts/check/check-name-leak.mjs': 100,
  // The entry point every pure-reader gate shares. Its whole body is the three decisions a gate
  // would otherwise each make alone -- a throw is a failure, failures go to stderr, an imported
  // module does nothing -- so its own suite drives all of them with the streams injected.
  'scripts/check/lib/gate-main.mjs': 100,
  'scripts/check/lib/js-tokens.mjs': 98,
  'scripts/check/lib/memory-corpus.mjs': 97,
  'scripts/check/lib/memory-record.mjs': 96,
  'scripts/check/lib/recall-runner.mjs': 100,
  'scripts/check/lib/corpus-labels.mjs': 99,
  'scripts/check/lib/corpus-evaluation.mjs': 100,
  'scripts/check/lib/owned-records.mjs': 100,
  'scripts/check/lib/corpus-comparison.mjs': 98,
  'scripts/check/lib/excluded-share.mjs': 100,
  'scripts/check/evaluate-corpus.mjs': 100,
  'scripts/check/lib/output-equivalence.mjs': 98,
  'scripts/check/lib/equivalence-shim.mjs': 100,
  // Owned process controls execute cold and cached baselines, actual shims and final verdicts.
  'scripts/check/check-output-equivalence.mjs': 99,
  'scripts/check/lib/manifest-schema.mjs': 100,
  // Real child processes exercise successful analysis, findings, crashes and JSONL framing.
  'scripts/check/lib/run-analyzer.mjs': 100,
  'scripts/check/lib/rust-test-modules.mjs': 100,
  // 79.3, not 81.7, and nothing became less tested: `planChangelog` was removed with the manual
  // changelog, and it was 77 COVERED lines. What remains uncovered is the same CLI entrypoint block
  // as before -- unreachable from an import-based test by construction -- so a fixed numerator over
  // a smaller denominator is a lower percentage. Two guards the deleted tests reached incidentally
  // (the exactly-one-site check, `cargoLockVersion` by name) now have direct tests, which is the
  // part of this drop that was real.
  'scripts/release/bump-version.mjs': 95,
  // Both the identity guard and real CLI adapter have owned success/refusal controls.
  'scripts/release/check-recovery-release.mjs': 100,
  // Measured at 85/87 lines (97.70%), including the portable CLI subprocess test
  // through Node's inherited coverage environment.
  'scripts/release/recover-npm-binaries.mjs': 97,
  'scripts/release/release-comparison.mjs': 98,
  'scripts/release/platform-package.mjs': 100,
  'scripts/release/prepare-npm-packages.mjs': 73,
  'scripts/release/publish-npm-packages.mjs': 98,
  // Both the release identity guard and its CLI environment adapter have owned controls.
  'scripts/release/validate-release-context.mjs': 100,
  'scripts/release/verify-npm-binaries.mjs': 98,
  'scripts/release/version-sites.mjs': 100,
}

/**
 * Production JS that the suites below do not load, each with the reason. Named here rather than
 * left out, because "absent from the report" and "fine" print identically -- this is the list that
 * makes the hole countable; closing it is tracked in the open issues.
 *
 * A file that is neither here nor in `JS_MODULES` fails the gate.
 */
export const JS_NOT_MEASURED = {
  'scripts/check/lib/duplication-run.mjs': 'duplication gate orchestrator; exercised by the duplication gate, inventory and work-floor owners have direct tests',
  'scripts/check/check-agent-skills.mjs': 'gate entry point, run as a process by CI and never imported',
  'scripts/check/check-collection-oracle.mjs': 'gate entry point; needs a release binary and the pinned Vitest devDependency, and spawns both per directory',
  'scripts/check/lib/collection-probe-runner.mjs': 'loaded by Vitest as its test runner inside a Vitest worker, never imported by a node --test suite; the run excludes it from coverage because a spawned worker can leak it into the report, and the collection oracle gate checks it against a self-check directory',
  'scripts/check/lib/collect-benchmarks.mjs': 'run as a child process by `collectBenchmarks`, never imported; it loads the pinned `vitest4` package and needs a directory to collect, and the collection oracle gate checks its output against the analyzer on every case that declares Vitest 4, with a floor on benchmarks compared',
  'scripts/check/check-title-properties.mjs': 'gate entry point; needs a release binary and the pinned Vitest devDependency, and spawns both over the generated title cases; the generation, shrinking and verdict it runs live in lib/title-cases.mjs, which its suite covers',
  'scripts/check/check-hooks-differential.mjs': 'gate entry point; needs a release binary and the pinned Vitest devDependency, and spawns both over the generated cases',
  'scripts/check/check-duplicates-corpus.mjs': 'gate entry point; needs a release binary',
  'scripts/check/check-duplication.mjs': 'gate entry point; needs jscpd',
  'scripts/check/check-fixture-isolation.mjs': 'gate entry point; needs a release binary',
  'scripts/check/check-recall.mjs': 'gate entry point; needs a release binary, and its assertions are over that binary\'s output rather than over in-process state',
  'scripts/check/check-release-workflow.mjs': 'gate entry point, run as a process by CI',
  'scripts/check/run-external-corpus.mjs': 'needs ~1GB of clones and a local, untracked manifest of the third-party repositories to clone',
  'scripts/check/verify-titles.mjs': 'gate entry point; needs a release binary AND the pinned Vitest devDependency (it spawns both to diff rendered titles against the runtime), and its interesting logic is the spawn sequence rather than in-process state',
}
