// Shared Action input, output and report-location contracts; no package dependencies.
import {lstatSync, realpathSync, statSync} from "node:fs";
import {dirname, join, relative, resolve, sep} from "node:path";
import {TARGETS, targetFor} from "../../../npm/lib/targets.mjs";
import {withinDirectory} from "./tool-runner.mjs";

// ---------------------------------------------------------------------------
// Platform resolution
// ---------------------------------------------------------------------------

/**
 * Linux is the only platform where the same (platform, arch) pair maps to two different release
 * targets (glibc vs musl), so it is the only one that needs libc detection at all.
 *
 * `process.report` exposes `header.glibcVersionRuntime` only when the running Node binary itself
 * is linked against glibc; a musl-linked Node (e.g. Alpine) omits that field entirely. That makes
 * presence/absence of the field a reliable proxy for the host's libc, without shelling out to
 * `ldd` or reading `/etc/os-release`. Any failure to even ask the question (a report API that
 * throws) is treated as musl: musl binaries only fail loudly on glibc hosts (missing dynamic
 * linker), while a glibc binary run under musl fails silently/confusingly, so the safer guess
 * under uncertainty is the one that fails loud.
 */
export function detectLibc(report = process.report) {
  try {
    return report?.getReport()?.header?.glibcVersionRuntime ? "gnu" : "musl";
  } catch {
    return "musl";
  }
}

/**
 * Resolves the running host to a release target from the shared platform manifest. Returns
 * `undefined` rather than throwing so the caller can report the unsupported platform by name
 * instead of the download step failing with an opaque 404.
 */
export function releaseTarget(
  platform = process.platform,
  arch = process.arch,
  libc = platform === "linux" ? detectLibc() : undefined,
  targets = TARGETS,
) {
  return targetFor(platform, arch, libc, targets);
}

// ---------------------------------------------------------------------------
// Argument construction
// ---------------------------------------------------------------------------

/**
 * Split comma/newline input into trimmed, nonempty entries.
 */
function splitList(value = "") {
  return value
    .split(/[\n,]+/)
    .map((entry) => entry.trim())
    .filter(Boolean);
}

/**
 * Normalizes the `reporters` input into the list of reporters the caller actually asked for
 * (before the JSON reporter is force-added by `buildArguments`). Shared between `buildArguments`
 * and the output-publishing logic in `runAction` so the two can never disagree about, e.g.,
 * whether the html reporter was requested.
 */
export function resolveReporters(reportersInput) {
  const reporters = splitList(reportersInput || "terminal");
  return reporters.length === 0 ? ["terminal"] : reporters;
}

/**
 * Builds the vitest-dedup CLI argument vector from the action's inputs.
 *
 * The JSON reporter is force-added rather than substituted: the action's outputs are parsed from
 * the JSON report, so it must always run, but a user who asked for `terminal` still wants terminal
 * output in the log too. Silently replacing their choice would make the log go quiet with no
 * indication why.
 */
export function buildArguments(inputs) {
  validateInputs(inputs);
  const args = [];

  if (inputs.config) {
    args.push("--config", inputs.config);
  }
  if (inputs.threshold !== undefined && inputs.threshold !== "") {
    args.push("--threshold", inputs.threshold);
  }

  const reporters = resolveReporters(inputs.reporters);
  if (!reporters.includes("json")) {
    reporters.push("json");
  }
  args.push("--reporters", reporters.join(","));

  if (inputs.output) {
    args.push("--output", inputs.output);
  }

  for (const rule of splitList(inputs.rule)) {
    args.push("--rule", rule);
  }

  // Boolean CLI flags take no value, so the only sound test is exact string equality against
  // "true" -- GitHub Actions always passes boolean-looking inputs through as strings, and anything
  // else (empty, "false", "1", a typo) must not silently turn the flag on.
  if (inputs.noMetrics === "true") {
    args.push("--no-metrics");
  }
  appendModeArguments(args, inputs);

  // Last and after `--`, so a path such as `--update-baseline` or `check` names a directory
  // instead of becoming a flag or the subcommand.
  args.push("--", inputs.path || ".");

  return args;
}

// ---------------------------------------------------------------------------
// Output extraction
// ---------------------------------------------------------------------------

/** Where a file-based reporter writes its report, given the `--output` prefix passed to the CLI. */
export function resolveReportPath(cwd, output, extension) {
  return resolve(cwd, `${output}.${extension}`);
}

/** Where the JSON reporter writes its report, given the `--output` prefix passed to the CLI. */
export function resolveJsonReportPath(cwd, output) {
  return resolveReportPath(cwd, output, "json");
}

/** Reject checkout-controlled parent links that redirect workspace reports outside the workspace. */
export function validateReportDirectory(cwd, reportPath) {
  const canonicalWorkspace = realpathSync(cwd);
  const workspace = [resolve(cwd), canonicalWorkspace].find((root) => withinDirectory(root, reportPath));
  // An explicitly external workflow output is an operator-selected destination.
  if (workspace === undefined) return;
  let parent = workspace;
  for (const component of relative(workspace, dirname(reportPath)).split(sep).filter(Boolean)) {
    parent = join(parent, component);
    try {
      try {
        lstatSync(parent);
      } catch (error) {
        // Missing suffixes will be created by the reporter. lstat distinguishes a dangling link.
        if (error.code === "ENOENT") return;
        throw error;
      }
      const canonical = realpathSync(parent);
      if (!withinDirectory(canonicalWorkspace, canonical) || !statSync(canonical).isDirectory()) {
        throw new Error("parent must resolve to a directory inside the working directory");
      }
    } catch (error) {
      throw new Error(`unsafe report output parent ${parent}: ${error.message}`, { cause: error });
    }
  }
}

/**
 * Converts a parsed JSON report plus the native exit code into the string-valued map that
 * action.yml's outputs declare. GitHub Actions outputs are always strings.
 *
 * When `report` is `null`/`undefined` -- the binary failed before writing one, or it was deleted
 * upfront and never replaced, see `runAction` -- this deliberately omits every finding-derived
 * output (`findings`, `errors`, `warnings`, `tests-analyzed`, `files-analyzed`, `incomplete`)
 * rather than reporting zeros. Zeros are indistinguishable from a genuinely clean run; omitting the
 * outputs entirely is the only way to avoid a stale or failed run being read as "no findings."
 */
/**
 * Checks that a parsed JSON report has the minimum shape `extractOutputs` needs to trust it:
 * `schemaVersion` present as a string, `findings` present as an array, and
 * `testsAnalyzed`/`filesAnalyzed` present as non-negative safe integers.
 *
 * This exists because "no report file" is not the only way the binary can fail to hand this
 * action something useful. A parseable-but-empty object (`{}`), or a report truncated mid-write to
 * a value that still parses as valid JSON, sails straight past `existsSync`/`JSON.parse` and would
 * otherwise be read by `extractOutputs` as a genuinely clean, zero-finding run -- the same
 * indistinguishable-from-success failure the missing-report check exists to prevent, just one step
 * later. This is deliberately a shape check, not a deep validation: it is not this action's job to
 * fully re-validate the JSON report schema (that belongs to the reporter that produces it), only to
 * refuse to extract outputs from something that could not possibly be one.
 */
export function isValidReportShape(report) {
  return (
    typeof report === "object" &&
    report !== null &&
    typeof report.schemaVersion === "string" &&
    Array.isArray(report.findings) &&
    Number.isSafeInteger(report.testsAnalyzed) && report.testsAnalyzed >= 0 &&
    Number.isSafeInteger(report.filesAnalyzed) && report.filesAnalyzed >= 0
  );
}

/**
 * Build string-valued Action outputs from the exit code and available report, returning only
 * the exit code when no report exists.
 */
export function extractOutputs(report, exitCode) {
  const outputs = { "exit-code": String(exitCode) };
  if (!report) {
    return outputs;
  }

  const findings = Array.isArray(report.findings) ? report.findings : [];
  const {errors, warnings} = severityCounts(findings);
  outputs.findings = String(findings.length);
  outputs.errors = String(errors);
  outputs.warnings = String(warnings);
  outputs["tests-analyzed"] = String(report.testsAnalyzed ?? 0);
  outputs["files-analyzed"] = String(report.filesAnalyzed ?? 0);
  outputs.incomplete = report.incomplete === true ? "true" : "false";
  // `findings`/`errors`/`warnings` above count every finding, baselined or not -- a baseline
  // changes what fails the gate, not what was found. These two say how that total splits, so a
  // workflow that reports on "new duplication" has the number without re-reading the report.
  const modes = report.modes ?? {};
  outputs.baselined = String(modes.baselined ?? 0);
  outputs["new-findings"] = String(modes.newFindings ?? 0);
  // The quality gate's figures, as the reports publish them: a report from before they existed
  // sets none, and a run with no eligible case has no percentage.
  appendQualityOutputs(outputs, report.qualityGate);
  return outputs;
}

// ---------------------------------------------------------------------------
// Exit-code mapping
// ---------------------------------------------------------------------------

/**
 * Maps the native vitest-dedup exit code to the action's step outcome.
 *
 * The binary's contract is deliberately three-valued (0 clean, 1 quality gate failed, 2
 * operational error) so CI can distinguish "your tests are duplicated" from "the analyzer itself
 * broke." Collapsing either failure code into the other -- or into a generic "step failed" with no
 * distinguishing message -- would destroy that distinction right where it is most useful. So this
 * function never remaps the number: it only decides whether the step should fail, and attaches a
 * message that names which of the two failure modes happened. The actual native code is still
 * published untouched via the `exit-code` output and via `process.exitCode`.
 */
export function describeExitCode(exitCode) {
  if (exitCode === 0) {
    return { failed: false, message: null };
  }
  if (exitCode === 1) {
    return {
      failed: true,
      message: "VitestDedup quality gate failed: the configured threshold or --fail-on-new limit was exceeded (exit code 1).",
    };
  }
  return {
    failed: true,
    message: `VitestDedup exited with an operational error, not a quality-gate failure (exit code ${exitCode}).`,
  };
}


/** Reject invalid enum inputs before building the native argument vector. */
function validateInputs(inputs) {
  if (inputs.globals !== undefined && !["", "false", "true"].includes(inputs.globals)) {
    throw new Error('invalid globals input; expected true, false, or empty');
  }
  if (inputs.vitestMajor !== undefined && !["", "3", "4", "5"].includes(inputs.vitestMajor)) {
    throw new Error('invalid vitest-major input; expected 3, 4, 5, or empty');
  }
  if (
    inputs.failOnIncomplete !== undefined &&
    inputs.failOnIncomplete !== "" &&
    !["false", "true", "any", "reads", "limits"].includes(inputs.failOnIncomplete)
  ) {
    throw new Error(
      `invalid fail-on-incomplete input "${inputs.failOnIncomplete}"; expected false, true, any, reads, or limits`,
    );
  }

}

/**
 * Read an Action input from its exact or portable environment key, falling back only when both
 * are absent.
 */
export function readInput(env, name, fallback) {
  const exact = `INPUT_${name.toUpperCase()}`;
  const portable = exact.replaceAll("-", "_");
  return env[exact] ?? env[portable] ?? fallback;
}


/** Append optional mode flags in their established CLI order. */
function appendModeArguments(args, inputs) {
  if (inputs.globals === "true") {
    args.push("--globals");
  }
  if (inputs.vitestMajor) {
    args.push("--vitest-major", inputs.vitestMajor);
  }
  // The CLI's selective modes read an `=`-value; "true" keeps the bare form for back-compat.
  if (inputs.failOnIncomplete === "true") {
    args.push("--fail-on-incomplete");
  } else if (["any", "reads", "limits"].includes(inputs.failOnIncomplete)) {
    args.push(`--fail-on-incomplete=${inputs.failOnIncomplete}`);
  }

  appendBaselineArguments(args, inputs);
}

/** Preserve optional quality-gate fields from reports that provide them. */
function appendQualityOutputs(outputs, gate) {
  if (gate && typeof gate.errorCases === "number" && typeof gate.eligibleCases === "number") {
    outputs["error-cases"] = String(gate.errorCases);
    outputs["eligible-cases"] = String(gate.eligibleCases);
    outputs["duplication-percentage"] = typeof gate.percentage === "number" ? String(gate.percentage) : "";
  }
}

/** Count severities independently of optional quality metadata. */
function severityCounts(findings) {
  let errors = 0;
  let warnings = 0;
  for (const finding of findings) {
    if (finding?.severity === "error") errors += 1;
    else if (finding?.severity === "warning") warnings += 1;
  }
  return {errors, warnings};
}

/** Append baseline, changed-scope and memory arguments in their original order. */
function appendBaselineArguments(args, inputs) {
  if (inputs.baseline) {
    args.push("--baseline", inputs.baseline);
  }
  // Only meaningful alongside a baseline, and the CLI rejects it without one. Passed through
  // rather than validated here so the CLI's own message is what the user sees.
  if (inputs.failOnNew !== undefined && inputs.failOnNew !== "") {
    args.push("--fail-on-new", inputs.failOnNew);
  }
  // `--changed-since` needs full history: `actions/checkout` defaults to depth 1, where the CLI
  // refuses outright rather than diffing against a truncated history.
  if (inputs.changedSince) {
    args.push("--changed-since", inputs.changedSince);
  }
  // Passed through unvalidated, like `fail-on-new`: the CLI's own message names a bad value.
  if (inputs.maxMemory) {
    args.push("--max-memory", inputs.maxMemory);
  }
  if (inputs.noMemoryCap === "true") {
    args.push("--no-memory-cap");
  }

}
