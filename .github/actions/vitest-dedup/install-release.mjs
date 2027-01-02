// Release download, integrity and provenance verification for the Action.
import {chmodSync, createWriteStream, existsSync, mkdirSync, readFileSync, rmSync} from "node:fs";
import {createHash, randomUUID} from "node:crypto";
import {tmpdir} from "node:os";
import {dirname, join} from "node:path";
import {pipeline} from "node:stream/promises";
import {setTimeout as delay} from "node:timers/promises";
import {createToolRunner, toolEnvironment} from "./tool-runner.mjs";
import {readInput} from "./contracts.mjs";
import {warningAnnotation} from "./annotations.mjs";
const REPO = "figueiredoluiz/vitest-dedup";

// ---------------------------------------------------------------------------
// Checksum verification
// ---------------------------------------------------------------------------

/**
 * Parses a `sha256sum`-style checksum file (`<hex digest>  <filename>`) and returns the digest.
 * Split out from `verifyChecksum` so the parsing/validation logic is testable without touching
 * disk.
 */
export function expectedDigestFromChecksumFile(content) {
  const first = content.trim().split(/\s+/)[0] ?? "";
  if (!/^[0-9a-f]{64}$/i.test(first)) {
    throw new Error(`checksum file did not contain a sha256 digest: ${content.trim()}`);
  }
  return first.toLowerCase();
}

/**
 * Verifies the downloaded archive against its published digest before it is extracted and
 * *executed* in the user's CI.
 *
 * Be precise about what this does and does not buy, because an earlier version of this comment
 * overclaimed and a reviewer was right to call it out. The checksum file is produced by the same
 * release job as the archive and published to the same release, so it is NOT an independent trust
 * root. What it defends against:
 *
 *   - Truncated, corrupted, or partially-written downloads.
 *   - A single mutated artifact whose sidecar digest was not correspondingly updated.
 *
 * What it does NOT defend against: anyone who can publish release assets at all. A compromised
 * release workflow, a stolen token with release-write scope, or a malicious change to
 * `release.yml` can publish a backdoored archive *and* a matching digest, and this function will
 * report success. Transport integrity against a network attacker comes from TLS to github.com,
 * not from here.
 *
 * The independent trust root is the build-provenance attestation the release workflow generates
 * (`actions/attest-build-provenance`), which is signed by GitHub's OIDC identity rather than by
 * the artifact's own pipeline. Verifying it requires the `gh` CLI, which is present on hosted
 * runners but not guaranteed on self-hosted ones, so it is checked when available rather than
 * made a hard prerequisite -- see `verifyAttestation`.
 *
 * On mismatch the archive is deleted before throwing, so a bad download can never be picked up by
 * a later run reusing the same path, and the failure cannot be mistaken for a usable file.
 */
export function verifyChecksum(archivePath, checksumPath) {
  const expected = expectedDigestFromChecksumFile(readFileSync(checksumPath, "utf8"));
  const actual = createHash("sha256").update(readFileSync(archivePath)).digest("hex").toLowerCase();
  if (actual !== expected) {
    rmSync(archivePath, { force: true });
    throw new Error(
      `checksum mismatch for ${archivePath}: expected ${expected}, got ${actual}. The downloaded file has been deleted.`,
    );
  }
}

/** `gh`'s documented exit status for "authentication required"; any other failure stays fatal. */
const GH_EXIT_AUTH_REQUIRED = 4;

/** Releases built before tag-only publishing; their provenance records `refs/heads/main`. */
const RELEASES_WITHOUT_TAG_PROVENANCE = new Set(["0.1.0"]);

/**
 * Returns the `gh attestation verify` identity flags for `version`: the attestation must come from
 * this repository's release workflow, built from the version's tag. `--repo` alone would accept any
 * workflow or ref in the repository.
 */
export function attestationIdentity(repository, version) {
  const identity = ["--repo", repository, "--signer-workflow", `${repository}/.github/workflows/release.yml`];
  if (!RELEASES_WITHOUT_TAG_PROVENANCE.has(version)) {
    identity.push("--source-ref", `refs/tags/v${version}`);
  }
  return identity;
}

/**
 * Verifies the archive's build-provenance attestation, when the tooling to do so is present.
 *
 * This is the check `verifyChecksum` cannot be: the attestation is signed by GitHub's OIDC
 * identity, not by the release pipeline that produced the artifact, so it still means something if
 * that pipeline is compromised.
 *
 * Deliberately advisory rather than fatal when the verifier cannot run: `gh` missing (self-hosted
 * runners may not ship it) or unauthenticated (`gh` exits 4 without a token). A FAILED verification
 * is always fatal — only an *unavailable* verifier is tolerated, and it says so loudly, so the
 * difference is never silent.
 *
 * `gh` refuses every API call without credentials, and a JavaScript action's environment carries no
 * token unless one is passed in, so `token` (the `token` input, defaulting to `github.token`) is
 * given to the `gh` child as `GH_TOKEN` and to nothing else.
 *
 * @returns {"verified" | "unavailable" } — throws on an actual verification failure.
 */
export function verifyAttestation(archivePath, repository, version, ...context) {
  const [runner, token = "", env = process.env] = context;
  return verifyReleaseAttestation(archivePath, {repository, version, runner, token, env});
}

/** Verify provenance using the named runtime context assembled by the public adapter. */
function verifyReleaseAttestation(archivePath, {repository, version, runner, token, env}) {
  if (runner === undefined) runner = createToolRunner({ env, cwd: dirname(archivePath) });
  const probe = runner("gh", ["--version"], { stdio: "ignore", env: toolEnvironment(env) });
  if (probe.error || probe.status !== 0) {
    warningAnnotation(
      `build-provenance attestation not verified: the \`gh\` CLI is unavailable on this runner. ` +
        `The SHA-256 digest was still checked, but it cannot attest to the artifact's origin.`,
    );
    return "unavailable";
  }
  const result = runner(
    "gh",
    ["attestation", "verify", archivePath, ...attestationIdentity(repository, version)],
    {
      stdio: "pipe",
      encoding: "utf8",
      env: toolEnvironment(env, token),
    },
  );
  // Advisory only when no token was supplied: with one, "authentication required" means the token
  // did not authenticate, which is a failure like any other.
  if (result.status === GH_EXIT_AUTH_REQUIRED && !token) {
    warningAnnotation(
      `build-provenance attestation not verified: the \`gh\` CLI is not authenticated. Leave the ` +
        `\`token\` input at its default (github.token) or pass a token. The SHA-256 digest was ` +
        `still checked, but it cannot attest to the artifact's origin.`,
    );
    return "unavailable";
  }
  if (result.status !== 0) {
    throw new Error(
      `build-provenance attestation failed for ${archivePath}. The archive's digest matched its ` +
        `published checksum, but its origin could not be verified against ${repository}. ` +
        `Refusing to execute it.\n${result.stderr ?? ""}`,
    );
  }
  return "verified";
}

/** Stop waiting for headers after 30 seconds; a responsive server may stream a large archive for longer. */
async function fetchReleaseHeaders(url, headers) {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), 30_000);
  try {
    return await fetch(url, { headers, signal: controller.signal });
  } finally {
    clearTimeout(timer);
  }
}

/** Retry transient failures on idempotent public API requests, including requests following redirects. */
async function fetchReleaseApi(url, headers) {
  const attempts = 3;
  for (let attempt = 1; ; attempt++) {
    try {
      const response = await fetchReleaseHeaders(url, headers);
      if (response.status < 500 || attempt === attempts) return response;
      await response.body?.cancel();
    } catch (cause) {
      if (attempt === attempts) throw new Error(`failed to fetch ${url}: ${cause.message}`, { cause });
    }
    await delay(500 * attempt);
  }
}

/**
 * Download files from one public release. If GitHub's download route is unavailable,
 * resolve exact filenames on the same tag and fetch their bytes through the release assets API.
 */
function releaseDownloader(version) {
  const api = `https://api.github.com/repos/${REPO}/releases`;
  const headers = { "user-agent": "vitest-dedup-action" };
  let assets;
  return async (name, destination) => {
    let url = `https://github.com/${REPO}/releases/download/v${version}/${name}`;
    let response = await fetchReleaseHeaders(url, headers).catch(() => null);
    if (!response || response.status >= 500) {
      await response?.body?.cancel();
      if (!assets) {
        const release = await fetchReleaseApi(`${api}/tags/v${version}`, headers);
        if (!release.ok) throw new Error(`failed to look up release v${version}: HTTP ${release.status}`);
        assets = (await release.json()).assets;
      }
      const id = assets.find(asset => asset.name === name)?.id;
      if (!Number.isSafeInteger(id) || id <= 0) throw new Error(`missing release asset ${name} on v${version}`);
      url = `${api}/assets/${id}`;
      response = await fetchReleaseApi(url, { ...headers, accept: "application/octet-stream" });
    }
    if (!response.ok || !response.body) throw new Error(`failed to download ${url}: HTTP ${response.status}`);
    await pipeline(response.body, createWriteStream(destination));
  };
}

/**
 * Validates a (leading-`v`-stripped) version string against the exact grammar release.yml's
 * `resolve` job enforces on tag/dispatch input: `^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$`.
 *
 * That workflow is the reference because it governs what can actually be published -- a version
 * this function accepts but the workflow would reject can never correspond to a real release, so
 * agreement is not optional. In particular this must reject a `+build` suffix and a hyphen inside
 * the prerelease identifier (e.g. `1.0.0+build` or `1.0.0-rc-1`): an earlier, looser pattern here
 * accepted both, let them pass validation, and then 404'd against every real release asset --
 * turning a validation bug into a confusing download failure instead of a clear error message.
 */
export function isValidReleaseVersion(version) {
  return /^\d+\.\d+\.\d+(?:-[0-9A-Za-z.]+)?$/.test(version);
}

/**
 * Downloads the release archive and its checksum for `version`/`target`, verifies the archive
 * before touching it any further, extracts it, and returns the executable binary's path with the
 * attestation verdict.
 */
export async function installRelease(rawVersion, target, env, workspace) {
  const version = rawVersion.replace(/^v/, "");
  if (!isValidReleaseVersion(version)) {
    throw new Error(`invalid release version: ${rawVersion}`);
  }

  const installDirectory = join(
    env.RUNNER_TEMP || env.TMPDIR || tmpdir(),
    "vitest-dedup-action",
    version,
    target.key,
    randomUUID(),
  );
  mkdirSync(installDirectory, { recursive: true });

  // Matches the naming convention produced by .github/workflows/release.yml: the archive stem is
  // `vitest-dedup-<version>-<target key>` (the manifest key, e.g. "linux-x64-gnu" -- not the Rust
  // target triple), always packaged as .tar.gz regardless of platform.
  const assetStem = `vitest-dedup-${version}-${target.key}`;
  const archive = join(installDirectory, `${assetStem}.tar.gz`);
  const checksum = `${archive}.sha256`;
  const download = releaseDownloader(version);

  await download(`${assetStem}.tar.gz`, archive);
  await download(`${assetStem}.tar.gz.sha256`, checksum);

  // Non-negotiable: verify before the archive is extracted or executed. The digest proves
  // integrity; the attestation below proves origin. Neither alone is sufficient, and both run
  // before a single byte is executed.
  verifyChecksum(archive, checksum);
  const runTool = createToolRunner({ env, cwd: installDirectory, workspace });
  const attestation = verifyAttestation(archive, REPO, version, runTool, readInput(env, "token", ""), env);

  const extracted = runTool("tar", ["-xf", archive, "-C", installDirectory], { stdio: "inherit" });
  if (extracted.error || extracted.status !== 0) {
    throw new Error(`failed to extract ${assetStem}.tar.gz`);
  }

  const binary = join(installDirectory, assetStem, target.binaryName);
  if (!existsSync(binary)) {
    throw new Error(`release archive did not contain the expected binary at ${binary}`);
  }
  if (target.platform !== "win32") {
    chmodSync(binary, 0o755);
  }
  return { binary, attestation };
}
