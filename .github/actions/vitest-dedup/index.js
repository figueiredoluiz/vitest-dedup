// GitHub Action runner for VitestDedup.
//
// Node 24, ESM, zero dependencies: this script runs via `runs: using: node24` in action.yml, which
// invokes it directly with the platform Node binary and no `npm install` step. There is no
// `node_modules`, so nothing here may `import` a package that is not part of Node itself.
//
// Pure logic (platform resolution, argument construction, output extraction, exit-code mapping) is
// factored into exported functions with no I/O, so index.test.mjs can drive them directly without a
// network, a filesystem, or a real vitest-dedup binary. Everything else in this file is the thin I/O
// shell around those functions: reading inputs, downloading and verifying the release, running it,
// and publishing results.
import {
  appendFileSync,
  existsSync,
  readFileSync,
  rmSync,
} from "node:fs";
import {randomUUID} from "node:crypto";
import {resolve} from "node:path";
import { spawnSync } from "node:child_process";
import { pathToFileURL } from "node:url";
import {installRelease} from "./install-release.mjs";
export {expectedDigestFromChecksumFile, verifyChecksum, attestationIdentity, verifyAttestation, isValidReleaseVersion} from "./install-release.mjs";
import {warningAnnotation, errorAnnotation} from "./annotations.mjs";
export {encodeAnnotationData, warningAnnotation, errorAnnotation} from "./annotations.mjs";
import {readInput, buildArguments, describeExitCode, extractOutputs, isValidReportShape, releaseTarget, resolveJsonReportPath, resolveReportPath, resolveReporters, validateReportDirectory} from "./contracts.mjs";
export {detectLibc, releaseTarget, resolveReporters, buildArguments, resolveReportPath, resolveJsonReportPath, isValidReportShape, extractOutputs, describeExitCode} from "./contracts.mjs";
import {analyzerEnvironment} from "./tool-runner.mjs";
export {analyzerEnvironment, createToolRunner, toolEnvironment, withoutVariables} from "./tool-runner.mjs";




// ---------------------------------------------------------------------------
// I/O shell
// ---------------------------------------------------------------------------

/**
 * Append a delimiter-framed GitHub output when configured, otherwise print the name/value
 * pair.
 */
function setOutput(env, name, value) {
  if (env.GITHUB_OUTPUT) {
    // The delimiter form (`name<<EOF\n...\nEOF`) is required because report paths and any future
    // multi-line output must round-trip safely; a plain `name=value` line breaks the moment the
    // value contains a newline.
    const delimiter = `vitest_dedup_${randomUUID()}`;
    appendFileSync(env.GITHUB_OUTPUT, `${name}<<${delimiter}\n${value}\n${delimiter}\n`);
  } else {
    console.log(`${name}=${value}`);
  }
}

/**
 * Read Action inputs, obtain and run the analyzer, validate its report and publish outputs;
 * return the effective exit code.
 *
 * Any failure before the outputs are published (input handling, install, an unremovable stale
 * report) still publishes `exit-code` = 2 and then rethrows. No analyzer verdict exists then, so
 * the exit code is the one output that can be stated truthfully, and a later step reading it must
 * not see an empty string and mistake the failure for a pass.
 */
export async function runAction({ env = process.env, cwd = process.cwd() } = {}) {
  const state = { published: false };
  try {
    return await analyze({ env, cwd }, state);
  } catch (error) {
    if (!state.published) {
      try {
        setOutput(env, "exit-code", "2");
      } catch {
        // The original failure is the one worth reporting.
      }
    }
    throw error;
  }
}

/** The body of `runAction`; sets `state.published` once the outputs are written. */
async function analyze({ env, cwd }, state) {
  const inputs = actionInputs(env);

  const outputPrefix = inputs.output || "reports/vitest-dedup";
  const jsonReportPath = resolveJsonReportPath(cwd, outputPrefix);
  const htmlRequested = resolveReporters(inputs.reporters).includes("html");
  // Computed unconditionally, even when this run did not request the html reporter: an earlier
  // invocation sharing the same output prefix may have left a `.html` behind, and a stale report
  // that a later artifact-upload step collects is indistinguishable from one this run produced.
  // `htmlRequested` still governs whether the `html-report` output is published.
  const htmlReportPath = resolveReportPath(cwd, outputPrefix, "html");

  // Both extensions share a parent. Validate before touching either stale report, even if HTML
  // was not requested. Pass the same resolved stem to the native writer: a link followed by `..`
  // must not make it write somewhere different from these checked cleanup paths.
  validateReportDirectory(cwd, jsonReportPath);
  inputs.output = jsonReportPath.slice(0, -".json".length);

  // Delete any report left over from an earlier run in this workspace *before* anything else that
  // can fail -- including, critically, before `installRelease` (download, checksum verification,
  // attestation, platform resolution). Every one of those can throw, and if this cleanup ran only
  // after them (as it previously did), a failure in any one of them would leave an older report
  // sitting at this path for a later workflow step (e.g. an artifact upload) to pick up and
  // mistake for this run's output -- an operational failure silently presented as clean or
  // unrelated results.
  rmSync(jsonReportPath, { force: true });
  rmSync(htmlReportPath, { force: true });

  const args = buildArguments(inputs);

  // Escape hatch used by index.test.mjs (and available to anyone running the action against a
  // locally built binary): skip the network entirely when a binary path is provided directly.
  const {binary, attestation} = await actionBinary(inputs, env, cwd);

  // `stdio: "inherit"` streams the child's stdout/stderr directly to the workflow log as it is
  // produced, rather than buffering it and printing it only after the process exits -- the
  // terminal reporter is meant to be watched live, not read after the fact.
  const result = spawnSync(binary, args, {
    cwd,
    stdio: "inherit",
    env: analyzerEnvironment(process.env),
  });

  let exitCode = result.status ?? 2;
  if (result.error) {
    errorAnnotation(`failed to start ${binary}: ${result.error.message}`);
    exitCode = 2;
  } else if (result.signal) {
    errorAnnotation(`vitest-dedup was terminated by signal ${result.signal}`);
    exitCode = 2;
  }

  // Only a report this invocation just produced may be read -- the stale copy was already removed
  // above, so its mere presence here proves this run wrote it.
  const loaded = loadReport(jsonReportPath, exitCode);
  const {report, reportProduced} = loaded;
  exitCode = loaded.exitCode;

  const outputs = actionOutputs(report, exitCode, {attestation, reportProduced, jsonReportPath, htmlRequested, htmlReportPath, outputPrefix});

  // Outputs are published before the step is allowed to fail below, so a later step that reads
  // `outputs.errors` (e.g. to post a PR comment) still works even when this step's own exit code
  // is non-zero.
  state.published = true;
  for (const [name, value] of Object.entries(outputs)) {
    setOutput(env, name, value);
  }

  // `incomplete` is a core product guarantee, not decoration: when the analysis could not fully
  // cover the corpus, a clean report proves nothing, and that has to be impossible to miss in a CI
  // log even if nobody is looking at the `incomplete` output.
  if (outputs.incomplete === "true") {
    warningAnnotation(
      "VitestDedup could not fully cover the corpus (incomplete=true). The absence of a finding is not proof that none exists.",
    );
  }

  const { failed, message } = describeExitCode(exitCode);
  if (failed) {
    errorAnnotation(message);
  }

  return exitCode;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    // Preserve the native exit code (0/1/2) verbatim -- see describeExitCode's comment on why
    // remapping it would destroy the distinction the whole action exists to surface.
    process.exitCode = await runAction();
  } catch (error) {
    errorAnnotation(`vitest-dedup action: ${error.message}`);
    process.exitCode = 2;
  }
}

/** Read exactly the Action input keys and their established defaults. */
function actionInputs(env) {
  return {
    path: readInput(env, "path", "."),
    config: readInput(env, "config", ""),
    threshold: readInput(env, "threshold", ""),
    reporters: readInput(env, "reporters", "terminal"),
    output: readInput(env, "output", "reports/vitest-dedup"),
    rule: readInput(env, "rule", ""),
    globals: readInput(env, "globals", "false"),
    vitestMajor: readInput(env, "vitest-major", ""),
    noMetrics: readInput(env, "no-metrics", "false"),
    failOnIncomplete: readInput(env, "fail-on-incomplete", "false"),
    baseline: readInput(env, "baseline", ""),
    failOnNew: readInput(env, "fail-on-new", ""),
    changedSince: readInput(env, "changed-since", ""),
    maxMemory: readInput(env, "max-memory", ""),
    noMemoryCap: readInput(env, "no-memory-cap", "false"),
    version: readInput(env, "version", ""),
  };
}

/** Choose the explicit binary or install the requested release after report cleanup. */
async function actionBinary(inputs, env, cwd) {
  let binary;
  let attestation;
  if (env.VITEST_DEDUP_BINARY) {
    binary = resolve(env.VITEST_DEDUP_BINARY);
    attestation = null;
  } else {
    const target = releaseTarget();
    if (!target) {
      throw new Error(
        `unsupported platform: no VitestDedup release is published for ${process.platform}/${process.arch}`,
      );
    }
    ({ binary, attestation } = await installRelease(inputs.version, target, env, cwd));
  }

  return {binary, attestation};
}

/** Read and validate only this invocation's report without discarding its exit status. */
function loadReport(jsonReportPath, exitCode) {
  const reportProduced = existsSync(jsonReportPath);
  let report = null;
  let unreadableReason = null;
  if (reportProduced) {
    try {
      report = JSON.parse(readFileSync(jsonReportPath, "utf8"));
    } catch (error) {
      unreadableReason = error.message;
    }
  }
  if (unreadableReason !== null) {
    // A report that exists but cannot be read or parsed (truncated mid-write, a directory at the
    // path) is the same operational failure as a malformed one. Throwing here would skip every
    // output, including the exit code.
    exitCode = 2;
    errorAnnotation(
      `the report at ${jsonReportPath} could not be read as JSON: ${unreadableReason}. Treating this as an ` +
        "operational failure, not a clean run. Finding-related outputs will not be published.",
    );
  } else if (!reportProduced) {
    exitCode = missingReport(jsonReportPath, exitCode);
  } else if (!isValidReportShape(report)) {
    // A1's sibling failure, and just as capable of defeating it: "the analyzer produced no report"
    // and "the analyzer produced a report this action cannot understand" are different operator
    // problems, but both must be operational failures, never a warning that lets zeroed-out
    // finding outputs pass as a clean run. A `{}`, or a report truncated mid-write to something
    // that still parses as valid JSON, would otherwise sail past the `existsSync` check above and
    // get read by `extractOutputs` as a genuine zero-finding run -- indistinguishable from success.
    // Escalate unconditionally, even if the native exit code already signaled a failure: this
    // action cannot trust anything it would extract from this file, so it must be treated the same
    // as no report at all for output purposes (see the `report = null` below), not merged with
    // whatever the native exit code otherwise meant.
    exitCode = 2;
    errorAnnotation(
      `the report at ${jsonReportPath} does not have the expected shape (schemaVersion: string, ` +
        "findings: array, testsAnalyzed/filesAnalyzed: non-negative safe integers). Treating this as an operational " +
        "failure, not a clean run: the analyzer produced a report this action cannot understand. " +
        "A likely cause is that the pinned `version` input names a VitestDedup release whose report " +
        "schema this action's parsing code predates or postdates -- check that the action and the " +
        "requested version are compatible. Finding-related outputs will not be published.",
    );
    report = null;
  }

  return {report, reportProduced, exitCode};
}

/** A successful native exit promises a report; other missing-report failures retain their status. */
function missingReport(jsonReportPath, exitCode) {
    if (exitCode === 0) {
      // A native exit code of 0 is a promise that the run was clean *and fully reported*. No
      // report file breaks that promise -- the binary either crashed after already deciding on a
      // 0 status, or the report never landed at this path for some other reason -- and treating
      // that as a warning (as this branch previously did) left the step green with every
      // finding-related output silently omitted: a passing step with no findings, indistinguishable
      // from a genuinely clean analysis. This is this project's most frequently recurring failure
      // mode (see A1 in the PR review), so it is escalated to an operational failure instead:
      // override the exit code to 2 and fail the step loudly, rather than let a broken run masquerade
      // as a clean one.
      exitCode = 2;
      errorAnnotation(
        `vitest-dedup exited 0 but no report was found at ${jsonReportPath}. Treating this as an ` +
          "operational failure rather than a clean run: a native exit code of 0 promises a complete " +
          "report, and that promise was broken. Finding-related outputs (findings, errors, warnings, " +
          "tests-analyzed, files-analyzed, incomplete) will not be published.",
      );
    } else {
      warningAnnotation(
        `no report was found at ${jsonReportPath} after the run. Finding-related outputs (findings, ` +
          "errors, warnings, tests-analyzed, files-analyzed, incomplete) will not be published. This " +
          "does not mean the run was clean -- check the run's exit code and log output above for the " +
          "actual failure.",
      );
    }
  return exitCode;
}

/** Assemble only outputs supported by this invocation and its requested reporters. */
function actionOutputs(report, exitCode, {attestation, reportProduced, jsonReportPath, htmlRequested, htmlReportPath, outputPrefix}) {
  const outputs = extractOutputs(report, exitCode);
  if (attestation) {
    outputs.attestation = attestation;
  }
  if (reportProduced) {
    outputs["json-report"] = jsonReportPath;
  }
  if (htmlRequested) {
    if (existsSync(htmlReportPath)) {
      outputs["html-report"] = htmlReportPath;
    } else {
      // Naming the exact expected path and the `output` input it was derived from, rather than
      // just saying "no html report", lets the operator tell at a glance whether the html reporter
      // simply didn't run or whether `--output` pointed somewhere they did not intend.
      warningAnnotation(
        `the html reporter was selected but no report was found at the expected path: ` +
          `${htmlReportPath} (derived from the "output" input: "${outputPrefix}"). If this path is ` +
          "not where you expected the html report, check the output input.",
      );
    }
  }

  return outputs;
}
