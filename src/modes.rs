//! Baseline and changed-file modes: the adoption path for a repository that already has findings.
//!
//! A team with hundreds of existing findings cannot turn a quality gate on. Their only options are
//! failing the build on day one or setting `--threshold` so high it gates nothing. Both are worse
//! than not running the tool. This module is the third option: record what the repository already
//! has, gate on what is added to it.
//!
//! Two independent mechanisms live here, and they answer different questions.
//!
//! - **A baseline** (`--baseline`) answers "which findings has this repository already accepted?"
//!   It is keyed on [`crate::model::Finding::fingerprint`], which is location-independent, so an
//!   accepted finding stays accepted when unrelated lines move above it.
//! - **Changed-file scoping** (`--changed-since`) answers "which findings touch what I just
//!   changed?" It narrows the *report*, never the analysis -- see "Changed files narrow the
//!   report, not the corpus" below, which is the single most important thing in this module.
//!
//! - **Inline suppressions** (`// vitest-dedup-disable-next-line` in the analyzed source)
//!   answer "this specific pair is intentional, and here is why". A baseline says "accept this
//!   debt"; a directive says "this is not debt". The directive is applied *before* the baseline,
//!   so an intentional pair never consumes baseline allowance and never lands in a
//!   `--update-baseline` file as accepted debt -- see [`apply_inline_suppressions`].
//!
//! Both modes above are modeled on CukeDedup's `src/modes.rs` (`--baseline`,
//! `--update-baseline`, `--fail-on-new`, `--changed-since`), down to the flag names: the same
//! author maintains both tools, and someone who has configured one should not have to relearn
//! the other. Deliberate differences are called out where they occur. The inline suppression is
//! VitestDedup's own (CukeDedup has no counterpart); it follows ESLint's
//! `eslint-disable-next-line` convention because that is where the ecosystem's muscle memory
//! lives.
//!
//! # Suppressed is not invisible
//!
//! A baselined finding is **still reported**, by every reporter, marked
//! [`Finding::baselined`](crate::model::Finding::baselined). It is excluded from the quality gate
//! and from nothing else. A mechanism that made accepted debt disappear from the report would turn
//! a baseline into a way to stop seeing the problem, which is the failure mode this whole codebase
//! is built to prevent.
//!
//! # Changed files narrow the report, not the corpus
//!
//! `--changed-since` does **not** restrict discovery, extraction, or analysis. Every discovered
//! file is read and compared exactly as in a full run; only findings are filtered afterwards, to
//! those with at least one participant in a changed file.
//!
//! This is not an implementation shortcut, it is the only correct shape for this tool's rules.
//! `duplicate-test` compares within one file, but `cross-file-duplicate` compares *across* files:
//! analyzing only the changed files would silently lose any duplicate whose twin lives in an
//! unchanged one, and would then report the changed file as clean. That is precisely the "silence
//! is not cleanliness" failure `AnalysisResult::incomplete` exists for, and it would be invisible
//! -- the run would look complete. Analyzing everything and filtering findings costs the same wall
//! clock as a full run and cannot produce that class of false clean. `--changed-since` is a
//! reporting-scope flag, never a performance flag.
//!
//! What filtering *can* still hide is a finding entirely within files you did not touch. That is
//! real narrowing, so [`retain_changed_findings`] reports how many findings it withheld and the
//! caller marks the run incomplete when that number is non-zero (see
//! `crate::analysis::analyze_with_budget`). A changed-files run that withheld nothing is
//! byte-for-byte a full run's report and is honestly reported as complete; one that withheld
//! something says so, loudly, rather than presenting a clean bill of health it cannot support.
//!
//! # Baseline content is untrusted
//!
//! The baseline file is repository content: it is committed, and on a pull request it is written
//! by whoever opened it. Only [`BaselineEntry::count`] and [`BaselineEntry::fingerprint`] are ever
//! read back into a decision. [`BaselineEntry::rule`] and [`BaselineEntry::tests`] are written for
//! the human reading the diff in code review and are **never** consulted, never printed, and never
//! compared -- so a crafted title in a baseline cannot influence what this tool suppresses, and
//! cannot reach a terminal through this path at all. They are sanitized and length-bounded on the
//! way *in* to the file as well, so the file itself stays reviewable.

mod listing;
mod revision;
pub use revision::{RevisionFiles, RevisionRoots};

use crate::model::{Finding, Location, FINGERPRINT_VERSION};
use crate::reporters::terminal_safe;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Version of the baseline file format. Bumped when the *file shape* changes; a mismatch is a
/// hard error naming `--update-baseline`, never a silent partial read.
pub const BASELINE_SCHEMA_VERSION: u32 = 1;

/// Largest baseline file that will be read. A baseline is one line per accepted finding plus
/// annotation; 8 MiB is far past any real repository's accepted debt and keeps a hostile or
/// corrupt file from being read into memory in full.
const MAX_BASELINE_BYTES: u64 = 8 * 1024 * 1024;

/// Largest number of entries accepted from a baseline file, matching
/// [`crate::analysis::MAX_FINDINGS`]'s order of magnitude: a baseline cannot meaningfully record
/// more distinct findings than one run can produce.
const MAX_BASELINE_ENTRIES: usize = 100_000;

/// Per-title cap for the human-readable annotation written into a baseline entry. Titles are
/// unbounded repository content; a baseline meant to be read in review must not contain a
/// paragraph-length line.
const MAX_BASELINE_TITLE_CHARS: usize = 200;

// -------------------------------------------------------------------------------------------
// The baseline file
// -------------------------------------------------------------------------------------------

/// The on-disk baseline: every finding this repository has accepted, with its multiplicity.
///
/// Serialized as JSON with two-space indentation and a trailing newline, entries sorted by
/// fingerprint. Both properties exist for code review rather than for the parser: a stable order
/// means accepting one new finding is a single added hunk in the diff instead of a reshuffle, and
/// one entry per object means the reviewer sees *which* finding was accepted, not only that a hash
/// count changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BaselineFile {
    /// Format version of this file. See [`BASELINE_SCHEMA_VERSION`].
    pub schema_version: u32,
    /// The fingerprint derivation these entries were computed with, e.g.
    /// `vitestDedupFingerprint/v3`.
    ///
    /// Recorded separately from the fingerprints themselves (which already embed it) so a stale
    /// baseline is detected in one comparison, with an actionable message, instead of silently
    /// matching nothing and reporting every accepted finding as new -- which would look exactly
    /// like a sudden regression and would be acted on as one.
    pub fingerprint_version: String,
    /// Accepted findings, sorted by fingerprint.
    pub findings: Vec<BaselineEntry>,
}

/// One accepted finding identity and how many findings may carry it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BaselineEntry {
    /// [`crate::model::Finding::fingerprint`]'s output, verbatim.
    pub fingerprint: String,
    /// How many findings carrying this fingerprint are accepted.
    ///
    /// Not implied to be `1`. `Finding::fingerprint`'s own doc comment documents that several
    /// genuinely different findings can share one fingerprint -- a run of more than two tests with
    /// one copy-pasted title is reported as a spanning set of pairwise findings, and two of those
    /// pairs can carry the identical `(path, title)` participant set. A baseline keyed on
    /// fingerprint *uniqueness* would accept one of those and report the rest as new, forever.
    /// Counting instead is the same choice CukeDedup's baseline loader makes.
    pub count: usize,
    /// The rule that produced it, for the human reading this file. Never read back.
    #[serde(default)]
    pub rule: String,
    /// The participating tests' full titles, for the human reading this file. Never read back.
    #[serde(default)]
    pub tests: Vec<String>,
}

/// A loaded baseline, reduced to the only thing matching consumes: fingerprint -> allowance.
#[derive(Debug, Clone, Default)]
pub struct Baseline {
    allowance: BTreeMap<String, usize>,
    total: usize,
}

impl Baseline {
    /// Total accepted findings across every fingerprint (the sum of the counts, not the number of
    /// distinct fingerprints).
    pub fn total(&self) -> usize {
        self.total
    }

    /// Whether this baseline accepts nothing at all.
    pub fn is_empty(&self) -> bool {
        self.total == 0
    }
}

/// What a `--update-baseline` run changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BaselineUpdate {
    /// Findings recorded in the rewritten file.
    pub recorded: usize,
    /// Accepted instances the rewrite added relative to the previous file.
    pub added: usize,
    /// Accepted instances the rewrite removed relative to the previous file.
    pub removed: usize,
}

/// Reads and validates a baseline file.
///
/// # Errors
///
/// Every failure here is operational (exit 2), never a quality-gate result: an unreadable,
/// oversized, malformed, stale, or self-contradicting baseline means the gate's input is unknown,
/// and a tool that fell back to "suppress nothing" would turn a corrupt file into a wall of
/// apparently-new findings, while one that fell back to "suppress everything" would turn it into a
/// silent pass. Neither is an answer, so neither is offered.
pub fn load_baseline(path: &Path) -> Result<Baseline> {
    let version = FINGERPRINT_VERSION;
    let text = crate::discovery::read_bounded(path, MAX_BASELINE_BYTES)
        .with_context(|| format!("reading baseline {}", path.display()))?
        .with_context(|| {
            format!(
                "baseline {} exceeds the {MAX_BASELINE_BYTES} byte limit",
                path.display()
            )
        })?;
    let file: BaselineFile = serde_json::from_str(&text)
        .with_context(|| format!("failed to parse baseline {}", path.display()))?;
    if file.schema_version != BASELINE_SCHEMA_VERSION {
        bail!(
            "baseline {} has schema version {} (this build understands {}); regenerate it with \
             --update-baseline",
            path.display(),
            file.schema_version,
            BASELINE_SCHEMA_VERSION
        );
    }
    if file.fingerprint_version != version {
        bail!(
            "baseline {} was computed with fingerprint version `{}` but this build emits `{}`; \
             its entries can no longer be matched. Regenerate it with --update-baseline and \
             re-review what it accepts.",
            path.display(),
            terminal_safe(&file.fingerprint_version),
            version
        );
    }
    if file.findings.len() > MAX_BASELINE_ENTRIES {
        bail!(
            "baseline {} has {} entries, past the {MAX_BASELINE_ENTRIES} entry limit",
            path.display(),
            file.findings.len()
        );
    }

    let mut allowance = BTreeMap::new();
    let mut total = 0usize;
    for entry in file.findings {
        if entry.count == 0 {
            bail!(
                "baseline {} accepts 0 occurrences of a fingerprint; remove the entry instead",
                path.display()
            );
        }
        if !entry.fingerprint.starts_with(&format!("{version}:")) {
            bail!(
                "baseline {} contains an entry whose fingerprint is not a `{version}` \
                 value; regenerate it with --update-baseline",
                path.display()
            );
        }
        // A repeated fingerprint is a merge artifact, not a legitimate shape: the writer emits one
        // entry per fingerprint with a count. Summing them silently would let a bad three-way
        // merge double an allowance and suppress a genuinely new finding.
        if allowance.insert(entry.fingerprint, entry.count).is_some() {
            bail!(
                "baseline {} lists the same fingerprint twice; entries must be unique and carry \
                 their multiplicity in `count` (likely a bad merge)",
                path.display()
            );
        }
        total = total.saturating_add(entry.count);
    }
    Ok(Baseline { allowance, total })
}

/// Rewrites `path` from `findings` and reports what changed relative to the file that was there.
///
/// Refusing to write from an incomplete run is the caller's job, not this function's -- see
/// `main.rs`. This function only records what it was given.
pub fn write_baseline(path: &Path, findings: &[Finding]) -> Result<BaselineUpdate> {
    let version = FINGERPRINT_VERSION;
    let previous = if path.is_file() {
        // A previous file that cannot be read at all is still worth reporting against, but an
        // unreadable one must not stop the rewrite the user explicitly asked for: treat it as
        // empty for the added/removed arithmetic rather than failing to record the current run.
        load_baseline(path).map(|baseline| baseline.allowance).ok()
    } else {
        Some(BTreeMap::new())
    }
    .unwrap_or_default();

    let file = build_baseline(findings, version);
    let current: BTreeMap<String, usize> = file
        .findings
        .iter()
        .map(|entry| (entry.fingerprint.clone(), entry.count))
        .collect();

    let update = BaselineUpdate {
        recorded: current.values().sum(),
        added: surplus(&current, &previous),
        removed: surplus(&previous, &current),
    };

    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating baseline directory {}", parent.display()))?;
    }
    let mut text =
        serde_json::to_string_pretty(&file).context("failed to serialize the baseline")?;
    text.push('\n');
    crate::atomic_write::write(path, |writer| {
        writer
            .write_all(text.as_bytes())
            .context("writing baseline content")
    })
    .with_context(|| format!("writing baseline {}", path.display()))?;
    Ok(update)
}

/// Builds the file body for `findings`: one entry per fingerprint, counted, sorted.
fn build_baseline(findings: &[Finding], version: &str) -> BaselineFile {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut annotations: BTreeMap<String, (String, Vec<String>)> = BTreeMap::new();
    for finding in findings {
        let fingerprint = finding.fingerprint();
        *counts.entry(fingerprint.clone()).or_default() += 1;
        annotations.entry(fingerprint).or_insert_with(|| {
            (
                finding.rule.id().to_owned(),
                finding.titles.iter().map(|title| annotate(title)).collect(),
            )
        });
    }
    BaselineFile {
        schema_version: BASELINE_SCHEMA_VERSION,
        fingerprint_version: version.to_owned(),
        // `BTreeMap` iteration is already fingerprint-sorted, which is the diffable order this
        // file's whole shape exists for.
        findings: counts
            .into_iter()
            .map(|(fingerprint, count)| {
                let (rule, tests) = annotations.remove(&fingerprint).unwrap_or_default();
                BaselineEntry {
                    fingerprint,
                    count,
                    rule,
                    tests,
                }
            })
            .collect(),
    }
}

/// Sanitizes and bounds a title for the human-readable annotation fields.
///
/// `terminal_safe` (not the JSON-flavored sanitizer) on purpose: this value lands in a file a
/// person opens in a diff viewer, and a raw newline inside a title would break one accepted
/// finding across several lines of the file and make the diff unreadable.
fn annotate(title: &str) -> String {
    let sanitized = terminal_safe(&crate::lang::text::display(title));
    if sanitized.chars().count() <= MAX_BASELINE_TITLE_CHARS {
        return sanitized;
    }
    let mut bounded: String = sanitized
        .chars()
        .take(MAX_BASELINE_TITLE_CHARS.saturating_sub(1))
        .collect();
    bounded.push('…');
    bounded
}

/// Total instances present in `left` beyond what `right` accounts for.
fn surplus(left: &BTreeMap<String, usize>, right: &BTreeMap<String, usize>) -> usize {
    left.iter()
        .map(|(fingerprint, count)| {
            count.saturating_sub(right.get(fingerprint).copied().unwrap_or_default())
        })
        .sum()
}

/// Marks every finding the baseline accounts for, and returns `(baselined, new)`.
///
/// Allowance is consumed in finding order, which is deterministic because findings are sorted
/// before this runs. The consequence that matters: a fingerprint recorded with `count: 2` marks
/// the first two findings carrying it and leaves a third as new, so *adding* another copy of an
/// already-accepted duplicate is still reported and still fails `--fail-on-new`. A set-membership
/// baseline would have accepted it silently forever.
pub fn apply_baseline(findings: &mut [Finding], baseline: &Baseline) -> (usize, usize) {
    let mut allowance = baseline.allowance.clone();
    let mut baselined = 0usize;
    let mut new = 0usize;
    for finding in findings.iter_mut() {
        let fingerprint = finding.fingerprint();
        match allowance.get_mut(&fingerprint) {
            Some(remaining) if *remaining > 0 => {
                *remaining -= 1;
                finding.baselined = true;
                baselined += 1;
            }
            _ => {
                finding.baselined = false;
                new += 1;
            }
        }
    }
    (baselined, new)
}

/// Builds a [`Baseline`] directly from findings, with no file in between -- the
/// `--baseline-from-ref` path, whose "baseline file" is the analyzed base revision itself.
///
/// Same counting rule as `build_baseline`/`load_baseline`: one allowance entry per distinct
/// fingerprint with its multiplicity. Not a serialization round-trip: the base revision's
/// findings never touch disk (the containment design below), so there is nothing to write or
/// re-read.
pub fn baseline_from_findings(findings: &[Finding]) -> Baseline {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for finding in findings {
        *counts.entry(finding.fingerprint()).or_default() += 1;
    }
    let total = counts.values().sum();
    Baseline {
        allowance: counts,
        total,
    }
}

/// Records every finding of a `--update-baseline` run as accepted, and clears the gate with it.
///
/// Separate from [`apply_baseline`] because the file being matched against was written *from* this
/// run: re-reading it to discover that it matches everything would be theatre. Zeroing
/// [`AnalysisResult::had_error_finding`](crate::model::AnalysisResult::had_error_finding) and
/// [`AnalysisResult::error_cases`](crate::model::AnalysisResult::error_cases)
/// here is sound only because the caller refuses to write a baseline from an incomplete run, and
/// truncation is the only way a finding could exist that this result does not carry.
pub fn mark_all_baselined(result: &mut crate::model::AnalysisResult) {
    for finding in &mut result.findings {
        finding.baselined = true;
    }
    result.modes.baseline_applied = true;
    result.modes.baselined = result.findings.len();
    result.modes.new_findings = 0;
    result.had_error_finding = false;
    result.error_cases = 0;
}

/// Keeps findings with at least one participant in `changed`; returns how many were withheld.
///
/// A finding is kept when *any* participant is in a changed file, not only the first: a
/// `cross-file-duplicate` between a file you touched and one you did not is exactly the finding a
/// changed-files run must surface, and keying on the primary location alone would drop half of
/// them depending on which side sorted first.
pub fn retain_changed_findings(findings: &mut Vec<Finding>, changed: &BTreeSet<PathBuf>) -> usize {
    let before = findings.len();
    findings.retain(|finding| {
        finding
            .locations
            .iter()
            .any(|location| changed.contains(&location.path))
            || (0..finding.locations.len()).any(|index| {
                finding
                    .registration_files_for(index)
                    .any(|file| changed.contains(file))
            })
    });
    before - findings.len()
}

// -------------------------------------------------------------------------------------------
// Baseline from a revision (--baseline-from-ref)
// -------------------------------------------------------------------------------------------

/// The per-file byte cap for a base revision's file content -- the same bound the working-tree
/// read applies ([`crate::discovery::MAX_SOURCE_FILE_BYTES`]). A dist file committed to the base
/// revision costs a skip diagnostic, not an unbounded allocation.
const MAX_REVISION_SOURCE_BYTES: u64 = crate::discovery::MAX_SOURCE_FILE_BYTES;

/// One analyzed-repository file's content at a revision: the path relative to the analysis root
/// (the form every later stage keys on) and the exact blob text.
pub struct RevisionSource {
    /// Tree-relative path, `/`-separated, as `git ls-tree` reported it.
    pub relative: PathBuf,
    /// The blob's text. `git cat-file` never applies smudge filters, so this is the committed
    /// bytes decoded as UTF-8; a non-UTF-8 blob is skipped exactly like an unreadable
    /// working-tree file.
    pub content: String,
}

/// Hands every admitted file's content out of `revision`'s tree to `visit`, one at a time and in
/// listing order, without ever checking anything out. `visit` returns whether to continue; after
/// it stops, no further blob is read, but a later non-blob entry is still refused. Returns how many
/// readable files were left unread.
///
/// This is the containment design the `--baseline-from-ref` row required before the flag could
/// exist, and every piece is load-bearing:
///
/// - **No checkout, no worktree, ever.** Hostile checkout-time code is the whole threat model:
///   `.gitattributes` smudge/clean filters, `core.fsmonitor`, and process-level hooks all
///   execute *working-tree* plumbing, and an analyzed repository controls all of them. File
///   content here arrives through `git cat-file --batch`, fed the object ids `git ls-tree`
///   listed -- plumbing that reads objects from the database and runs nothing from the tree. The analyzed repository never
///   gets code execution from being analyzed.
/// - **The revision never reaches git as an option.** It is resolved through
///   `resolve_commit`, which passes `--end-of-options` and verifies the `<commit>` suffix --
///   the same treatment `--changed-since` gets, so a revision crafted to look like a flag is an
///   error, not an injection.
/// - **Admission is narrow and fail-closed.** A base file is analyzed only if its extension
///   classifies as source (the same classifier the working-tree walk uses) and it matches the
///   caller's include globs without matching the exclude globs. Two documented narrowings fall
///   out of not re-running project/config discovery against a tree: per-project `include`
///   overrides and in-source candidates are not applied to the base run, and `.gitignore`
///   files are read from the working tree, not from the revision. Each narrowing can only
///   SHRINK the base run's finding set, which for a gate means reporting more findings as new
///   than strictly necessary -- the visible, fail-closed direction -- never silently accepting
///   one.
/// - **Inherited `GIT_*` environment is stripped** (`git_at`), so a hook or CI matrix
///   exporting `GIT_DIR` cannot point the base read at some other repository's objects.
pub fn revision_sources(
    root: &Path,
    revision: &str,
    include_globs: &[String],
    exclude_globs: &[String],
    visit: impl FnMut(RevisionSource) -> Result<bool>,
) -> Result<usize> {
    use std::io::{Read, Seek, Write};
    let roots = SourceSelection::new(root, revision, include_globs, exclude_globs)?;
    // Standalone callers have no dependency index. Keep only positions of oversized blobs.
    // Scratch beyond 64 KiB spills to an anonymous file.
    let mut oversized = tempfile::spooled_tempfile(64 * 1024);
    let mut position = 0u64;
    roots.entries(true, |entry| {
        if entry.kind == b"blob" {
            if entry.oversized()? {
                oversized.write_all(&position.to_le_bytes())?;
            }
            position += 1;
        }
        Ok(())
    })?;
    oversized.write_all(&u64::MAX.to_le_bytes())?;
    oversized.rewind()?;
    let mut next_position = || -> Result<u64> {
        let mut bytes = [0; 8];
        oversized.read_exact(&mut bytes)?;
        Ok(u64::from_le_bytes(bytes))
    };
    let mut next = next_position()?;
    position = 0;
    deliver_revision_sources(
        &roots,
        |_| {
            let skip = position == next;
            if skip {
                next = next_position()?;
            }
            position += 1;
            Ok(skip)
        },
        visit,
    )
}

/// Selected baseline sources in Git order, pinned to the same commit as their metadata preflight.
struct SourceSelection {
    root: PathBuf,
    commit: String,
    include: globset::GlobSet,
    exclude: globset::GlobSet,
}

impl SourceSelection {
    /// Resolve the ref and compile its selection once for preflight and delivery.
    fn new(root: &Path, revision: &str, include: &[String], exclude: &[String]) -> Result<Self> {
        let root = root
            .canonicalize()
            .context("resolving the base revision analysis directory")?;
        let commit = revision_commit(&root, revision)?;
        Ok(Self {
            root,
            commit,
            include: compile_revision_globs(include, "include")?,
            exclude: compile_revision_globs(exclude, "exclude")?,
        })
    }

    /// Apply source admission to one record in the analysis subtree. Git's prefix ends in '/'.
    fn selected<'a>(&self, entry: &'a [u8], prefix: &[u8]) -> Result<Option<AdmittedEntry<'a>>> {
        let Some(tab) = entry.iter().position(|byte| *byte == b'\t') else {
            bail!("git returned an unreadable listing entry for the base revision");
        };
        let Some(name) = entry[tab + 1..].strip_prefix(prefix) else {
            return Ok(None);
        };
        let path_text = std::str::from_utf8(name)
            .with_context(|| "git returned a non-UTF-8 file name for the base revision")?;
        let relative = Path::new(path_text);
        // A tree path cannot escape its tree, but admission is asserted here rather than
        // assumed: the classifier and the globs decide, and anything they decline is skipped.
        if crate::discovery::classify_source_file(relative).is_none() {
            return Ok(None);
        }
        let forward = path_text.replace('\\', "/");
        if self.exclude.is_match(Path::new(&forward)) || !self.include.is_match(Path::new(&forward))
        {
            return Ok(None);
        }
        let mut fields = entry[..tab]
            .split(u8::is_ascii_whitespace)
            .filter(|field| !field.is_empty())
            .skip(1);
        let (Some(kind), Some(object)) = (fields.next(), fields.next()) else {
            bail!(
                "git returned an unreadable listing entry for base file `{}`",
                terminal_safe(path_text)
            );
        };
        Ok(Some(AdmittedEntry {
            path_text,
            kind,
            object,
            size: fields.next(),
        }))
    }
    /// Run the visitor before reading another NUL-delimited listing record.
    fn entries(
        &self,
        with_sizes: bool,
        mut visit: impl FnMut(AdmittedEntry<'_>) -> Result<()>,
    ) -> Result<()> {
        let mut command = git_at(&self.root);
        command.args(["ls-tree", "-r", "-z"]);
        if with_sizes {
            command.arg("-l");
        }
        listing::visit(
            command.arg("--").arg(&self.commit),
            "listing the base revision's files",
            |entry| {
                if let Some(selected) = self.selected(entry, b"")? {
                    visit(selected)?;
                }
                Ok(())
            },
        )
    }
}

/// Deliver preflighted sources one at a time and count readable entries after a visitor stops.
fn deliver_revision_sources(
    roots: &SourceSelection,
    mut oversized: impl FnMut(&str) -> Result<bool>,
    mut visit: impl FnMut(RevisionSource) -> Result<bool>,
) -> Result<usize> {
    let mut reader = None;
    let mut stopped = false;
    let mut unread = 0;
    roots.entries(false, |entry| {
        let AdmittedEntry {
            path_text,
            kind,
            object,
            ..
        } = entry;
        // Skips and refusals are reported in listing order, exactly where the per-file read used
        // to report them, so stderr is unchanged.
        //
        // An admitted entry that is not a blob (a submodule gitlink named like a test file) is an
        // operational error, as an unreadable file always was: skipping it would leave a silent
        // gap that makes the gate more lenient than it claims.
        if kind != b"blob" {
            bail!(
                "git failed while reading base file `{}`: not a blob ({})",
                terminal_safe(path_text),
                terminal_safe(&String::from_utf8_lossy(kind))
            );
        }
        let too_large = oversized(path_text)?;
        if stopped {
            unread += usize::from(!too_large);
            return Ok(());
        }
        if too_large {
            eprintln!(
                "vitest-dedup: skipping {} in the base revision: exceeds the byte limit",
                terminal_safe(path_text)
            );
            return Ok(());
        }
        if reader.is_none() {
            reader = Some(BlobReader::spawn(&roots.root)?);
        }
        let blob = match reader
            .as_mut()
            .expect("spawned above")
            .read(&String::from_utf8_lossy(object))
        {
            Ok(blob) => blob,
            Err(error) => {
                // Reap the process and keep what git said before reporting the failure.
                let said = reader.take().map(BlobReader::abort).unwrap_or_default();
                let said = said.trim();
                return Err(error).with_context(|| {
                    let git = if said.is_empty() {
                        String::new()
                    } else {
                        format!(": {}", terminal_safe(said))
                    };
                    format!(
                        "git failed while reading base file `{}`{git}",
                        terminal_safe(path_text)
                    )
                });
            }
        };
        let content = match String::from_utf8(blob) {
            Ok(content) => content,
            Err(_) => {
                eprintln!(
                    "vitest-dedup: skipping {} in the base revision: not valid UTF-8",
                    terminal_safe(path_text)
                );
                return Ok(());
            }
        };
        stopped = !visit(RevisionSource {
            relative: path_text.into(),
            content,
        })?;
        Ok(())
    })?;
    if let Some(reader) = reader {
        reader.finish()?;
    }
    Ok(unread)
}

/// Validate and pin a revision once before either root streaming or dependency lookup.
fn revision_commit(root: &Path, revision: &str) -> Result<String> {
    if revision.trim().is_empty() || revision.starts_with('-') {
        bail!(
            "invalid --baseline-from-ref revision `{}`",
            terminal_safe(revision)
        );
    }
    ensure_git_repository(root, "--baseline-from-ref")?;
    ensure_not_shallow(root, "--baseline-from-ref")?;
    resolve_commit(root, revision, "--baseline-from-ref")
}

/// One `git cat-file --batch` process answering blob reads by object id, one at a time.
///
/// Request/response, never pipelined: cat-file flushes after each object, so writing one id and
/// reading its whole answer before the next cannot fill both pipes and deadlock. Only hex object
/// ids from `git ls-tree` reach its stdin -- never a path -- and it reads objects from the
/// database, so it runs nothing from the analyzed tree.
struct BlobReader {
    child: std::process::Child,
    /// `None` once closed; closing it is how cat-file is told to exit.
    input: Option<std::process::ChildStdin>,
    output: std::io::BufReader<std::process::ChildStdout>,
    /// `None` once joined.
    stderr: Option<std::thread::JoinHandle<String>>,
}

/// Selected metadata borrowed from the current bounded listing record.
struct AdmittedEntry<'a> {
    path_text: &'a str,
    /// The object type `ls-tree` reported; anything but `blob` is refused in the read loop.
    kind: &'a [u8],
    object: &'a [u8],
    size: Option<&'a [u8]>,
}

impl AdmittedEntry<'_> {
    /// Resolve a blob size during preflight, while Git can still inspect its object.
    fn oversized(&self) -> Result<bool> {
        let size = self
            .size
            .and_then(|raw| std::str::from_utf8(raw).ok())
            .and_then(|text| text.parse::<u64>().ok())
            .with_context(|| {
                format!(
                    "git could not read the size of base file `{}` from local objects",
                    terminal_safe(self.path_text)
                )
            })?;
        Ok(size > MAX_REVISION_SOURCE_BYTES)
    }
}

/// How much of a child's stderr [`drain_stderr`] keeps for an error message: 64 KiB.
const MAX_KEPT_STDERR_BYTES: u64 = 64 * 1024;

/// Reads `pipe` to its end on a separate thread and returns the first [`MAX_KEPT_STDERR_BYTES`]
/// as text. Draining is what keeps the child from blocking on a full stderr pipe -- mid-batch or
/// at exit -- while this side waits on stdout or `wait()`; the excess is discarded.
fn drain_stderr(
    pipe: impl std::io::Read + Send + 'static,
) -> std::io::Result<std::thread::JoinHandle<String>> {
    std::thread::Builder::new().spawn(move || {
        use std::io::Read;
        let mut pipe = pipe;
        let mut kept = Vec::new();
        let _ = pipe
            .by_ref()
            .take(MAX_KEPT_STDERR_BYTES)
            .read_to_end(&mut kept);
        let _ = std::io::copy(&mut pipe, &mut std::io::sink());
        String::from_utf8_lossy(&kept).into_owned()
    })
}

impl BlobReader {
    /// Starts the batch process at `root`.
    fn spawn(root: &Path) -> Result<Self> {
        let mut child = git_at(root)
            .args(["cat-file", "--batch"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .with_context(|| "git failed to start reading the base revision's files")?;
        let input = child.stdin.take().context("git cat-file has no stdin")?;
        let output = child.stdout.take().context("git cat-file has no stdout")?;
        let mut reader = Self {
            child,
            input: Some(input),
            output: std::io::BufReader::new(output),
            stderr: None,
        };
        let pipe = reader
            .child
            .stderr
            .take()
            .context("git cat-file has no stderr")?;
        reader.stderr = Some(drain_stderr(pipe).context("starting git cat-file's stderr reader")?);
        Ok(reader)
    }

    /// Returns the bytes of blob `object`. A missing object, a non-blob, or the process ending
    /// mid-answer is an error, never an empty file.
    fn read(&mut self, object: &str) -> Result<Vec<u8>> {
        use std::io::{BufRead, Read, Write};
        #[cfg(test)]
        BLOB_READS.with(|reads| reads.set(reads.get() + 1));
        let input = self
            .input
            .as_mut()
            .context("git cat-file input is closed")?;
        writeln!(input, "{object}")?;
        input.flush()?;
        let mut header = String::new();
        if self.output.read_line(&mut header)? == 0 {
            bail!("git cat-file ended before answering");
        }
        let fields: Vec<&str> = header.split_whitespace().collect();
        let size = match fields.as_slice() {
            [_, "blob", size] => size.parse::<usize>()?,
            _ => bail!("unexpected git cat-file answer `{}`", header.trim()),
        };
        // The contents are followed by one newline.
        let mut blob = vec![0; size + 1];
        self.output.read_exact(&mut blob)?;
        if blob.pop() != Some(b'\n') {
            bail!("git cat-file answer was not newline-terminated");
        }
        Ok(blob)
    }

    /// Closes the request stream and requires a clean exit.
    fn finish(mut self) -> Result<()> {
        self.input = None;
        let status = self.child.wait()?;
        let stderr = self.join_stderr();
        if !status.success() {
            bail!(
                "git failed while reading the base revision's files: {}",
                terminal_safe(stderr.trim())
            );
        }
        Ok(())
    }

    /// Stops the process after a failed read: closes its input, kills and reaps it, and returns
    /// what it wrote to stderr so the caller can report it with the failure.
    fn abort(mut self) -> String {
        self.stop();
        self.join_stderr()
    }

    /// Closes the input, then kills and reaps the process; a no-op once it has been waited on.
    fn stop(&mut self) {
        self.input = None;
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }

    /// Joins the stderr drainer once; later calls return an empty string.
    fn join_stderr(&mut self) -> String {
        self.stderr
            .take()
            .map(|stderr| stderr.join().unwrap_or_default())
            .unwrap_or_default()
    }
}

impl Drop for BlobReader {
    /// Reaps a reader abandoned on an early return, so no `git` process outlives the read.
    fn drop(&mut self) {
        self.stop();
        self.join_stderr();
    }
}

/// Compiles the admission globs for a base-revision read with discovery's own compiler, so the
/// base pass admits exactly the paths the working-tree run would (single wildcards stay within a
/// path component, a leading `./` is stripped).
fn compile_revision_globs(patterns: &[String], kind: &str) -> Result<globset::GlobSet> {
    crate::config::compile_glob_set(patterns, kind)
        .with_context(|| format!("compiling {kind} globs for the base revision read"))
}

// -------------------------------------------------------------------------------------------
// Inline suppressions
// -------------------------------------------------------------------------------------------

/// The exact text an inline suppression directive starts with (after optional whitespace).
///
/// Everything after the token on the same line is the directive's free-form reason -- "this pair
/// is intentional" belongs next to the code, and the reason is for the human who reads the
/// source later, not for this tool, which never prints it (the finding is gone; the explanation
/// stays where the code is).
pub const INLINE_SUPPRESSION_DIRECTIVE: &str = "// vitest-dedup-disable-next-line";

/// One inline suppression found in one analyzed source file: the directive on `line` suppresses
/// findings whose participant declaration starts on `line + 1` of `path`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineSuppression {
    /// The file the directive sits in, relative to the analysis root -- the same form
    /// [`crate::model::Location::path`] uses, so matching is a direct comparison.
    pub path: PathBuf,
    /// 1-indexed line the directive itself occupies.
    pub line: u32,
    /// The rest of the directive line, trimmed -- the author's stated reason. Unused by the
    /// tool; retained so a future report that wants to surface the reasons has them.
    #[allow(dead_code)]
    pub reason: String,
}

/// Scans one file's source for inline suppression directives.
///
/// Line-oriented on purpose: the directive is a comment convention, and this scan asks the same
/// question a reader does -- does a line announce itself as a suppression? The prefix is
/// specific enough that a false positive requires a string literal line starting with `// `
/// plus the exact token, which is the author writing the text; the failure direction is
/// over-suppression of one finding, not a false merge. `path` must already be relativized (the
/// caller in `main` uses the same `relativize_test_path` the findings' locations go through).
pub fn scan_inline_suppressions(source: &str, path: PathBuf) -> Vec<InlineSuppression> {
    inline_directives(source)
        .map(|(line, reason)| InlineSuppression {
            path: path.clone(),
            line,
            reason: reason.to_owned(),
        })
        .collect()
}

/// Recognize a directive once for both the public scanner and the retained run index.
fn inline_directives(source: &str) -> impl Iterator<Item = (u32, &str)> {
    source.lines().enumerate().filter_map(|(index, line)| {
        let reason = line
            .trim_start()
            .strip_prefix(INLINE_SUPPRESSION_DIRECTIVE)?;
        Some(((index + 1) as u32, reason.trim()))
    })
}

/// Removes every finding with at least one participant suppressed by a directive, returning how
/// many were removed, and drops suppressed tests from the cases the kept findings stand for.
///
/// A finding is suppressed when *any* participant site carries the directive -- the author
/// wrote it at one test's declaration, and the finding is about that test's relationship to
/// another; "this pair is intentional" suppresses the pair.
///
/// **The precedence this ordering establishes** (the caller runs this before
/// [`apply_baseline`]): a suppressed finding never consumes baseline allowance, never appears
/// in a report, never reaches the quality gate, and is never recorded by `--update-baseline`.
/// A baseline is a record of accepted debt; an inline suppression is a claim that the finding
/// is not debt at all -- and the stronger claim wins by running first. A finding suppressed
/// here would otherwise sit in every baseline file forever as "accepted" on every re-record,
/// which is not what either mechanism means.
pub fn apply_inline_suppressions(
    findings: &mut Vec<Finding>,
    suppressions: &[InlineSuppression],
) -> usize {
    if suppressions.is_empty() {
        return 0;
    }
    InlineSuppressionIndex::new(suppressions).apply(findings)
}

/// Indexes suppressed declaration lines for suite coverage and final reporting.
#[derive(Default)]
pub struct InlineSuppressionIndex(crate::memory::RetainedMap<PathBuf, Box<[u32]>>);

impl crate::memory::HeapBytes for InlineSuppressionIndex {
    fn heap_bytes(&self) -> usize {
        self.0.heap_bytes()
    }
}

impl InlineSuppressionIndex {
    /// Filter findings using the index already retained for this analysis.
    pub fn apply(&self, findings: &mut Vec<Finding>) -> usize {
        if self.0.is_empty() {
            return 0;
        }
        let suppressed = |location: &Location| self.contains(location);
        let before = findings.len();
        findings.retain(|finding| !finding.locations.iter().any(suppressed));
        // A kept finding can still stand for a suppressed test it does not list, such as a
        // declaration reduced behind another or a test inside a suite copy: that case is not charged.
        for finding in findings.iter_mut() {
            finding.cases.retain(|(location, ..)| !suppressed(location));
            if let Some(covers) = &mut finding.covers {
                covers.cases.retain(|(location, ..)| !suppressed(location));
            }
        }
        before - findings.len()
    }

    /// Records the declaration line immediately following each directive.
    pub(crate) fn new(suppressions: &[InlineSuppression]) -> Self {
        let mut by_path = BTreeMap::<&Path, BTreeSet<u32>>::new();
        for directive in suppressions {
            if let Some(line) = directive.line.checked_add(1) {
                by_path.entry(&directive.path).or_default().insert(line);
            }
        }
        let mut index = Self::default();
        for (path, lines) in by_path {
            index.0.insert(path.to_owned(), lines.into_iter().collect());
        }
        index
    }

    /// Retain just the declaration line for each directive, sharing one path per source.
    pub fn scan(&mut self, source: &str, path: &Path) {
        let mut lines: Vec<_> = inline_directives(source)
            .filter_map(|(line, _)| line.checked_add(1))
            .collect();
        if lines.is_empty() {
            return;
        }
        let path = path.to_owned();
        if let Some(previous) = self.0.get(&path) {
            if lines
                .iter()
                .all(|line| previous.binary_search(line).is_ok())
            {
                return;
            }
            lines.extend_from_slice(previous);
            lines.sort_unstable();
            lines.dedup();
        }
        self.0.insert(path, lines.into_boxed_slice());
    }

    /// Whether a declaration location has an inline directive.
    pub(crate) fn contains(&self, location: &Location) -> bool {
        self.0
            .get(&location.path)
            .is_some_and(|lines| lines.binary_search(&location.span.start.line).is_ok())
    }
}

// -------------------------------------------------------------------------------------------
// Changed files
// -------------------------------------------------------------------------------------------

/// Git environment variables a parent `git` exports to the processes it spawns.
///
/// They outrank a child invocation's `-C`, so leaving them in place would point changed-file mode
/// at whichever repository invoked the hook rather than at the analyzed root. Borrowed verbatim
/// from CukeDedup's `modes.rs`, which found this the hard way.
pub(crate) const INHERITED_GIT_VARIABLES: [&str; 8] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_PREFIX",
    "GIT_CEILING_DIRECTORIES",
];

#[cfg(test)]
thread_local! {
    /// Test-only count of `git` commands built on this thread by [`git_at`].
    static GIT_SPAWNS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Test-only count of blobs this thread read through [`BlobReader::read`].
    static BLOB_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Build a read-only Git invocation at `root`, independent of inherited command settings.
fn git_at(root: &Path) -> Command {
    #[cfg(test)]
    GIT_SPAWNS.with(|spawns| spawns.set(spawns.get() + 1));
    let mut command = Command::new("git");
    for variable in INHERITED_GIT_VARIABLES {
        command.env_remove(variable);
    }
    for (name, _) in std::env::vars_os() {
        if name
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            command.env_remove(name);
        }
    }
    command.envs([
        ("GIT_TERMINAL_PROMPT", "0"),
        ("GIT_OPTIONAL_LOCKS", "0"),
        ("GIT_NO_LAZY_FETCH", "1"),
        ("GIT_ALLOW_PROTOCOL", ""),
    ]);
    command
        .args([
            "--no-pager",
            "--no-replace-objects",
            "-c",
            "core.fsmonitor=",
            "-c",
            "core.hooksPath=/dev/null",
            "-C",
        ])
        .arg(root);
    command
}

/// Read effective conversion drivers without executing them; later empty values override earlier ones.
fn conversion_drivers(config: &[u8]) -> Result<BTreeSet<String>> {
    let mut effective = BTreeMap::new();
    for record in config
        .split(|byte| *byte == 0)
        .filter(|record| !record.is_empty())
    {
        let separator = record
            .iter()
            .position(|byte| *byte == b'\n')
            .context("Git returned a filter setting without a value")?;
        let key =
            std::str::from_utf8(&record[..separator]).context("Git filter name is not UTF-8")?;
        effective.insert(key, !record[separator + 1..].is_empty());
    }
    effective
        .into_iter()
        .filter(|(_, enabled)| *enabled)
        .map(|(key, _)| {
            key.strip_suffix(".clean")
                .or_else(|| key.strip_suffix(".process"))
                .filter(|driver| driver.starts_with("filter."))
                .map(str::to_owned)
                .context("Git returned an unexpected filter setting")
        })
        .collect()
}

/// Refuse a needed executable conversion instead of silently comparing unconverted file bytes.
fn git_worktree_at(root: &Path) -> Result<Command> {
    let output = git_at(root)
        .args([
            "config",
            "--null",
            "--get-regexp",
            r"^filter\..*\.(clean|process)$",
        ])
        .output()
        .context("failed to read Git conversion settings for --changed-since")?;
    // `git config --get-regexp` exits 1 when there are no matching settings.
    if !output.status.success() && output.status.code() != Some(1) {
        bail!(
            "could not read Git conversion settings for --changed-since: {}",
            terminal_safe(String::from_utf8_lossy(&output.stderr).trim())
        );
    }
    let drivers = conversion_drivers(&output.stdout)?;
    let mut command = git_at(root);
    let mut slot = 0;
    for driver in drivers {
        for (setting, value) in [("clean", ""), ("process", ""), ("required", "true")] {
            if driver.contains('=') {
                // Environment pairs preserve names that cannot be represented by -c key=value.
                command.env(
                    format!("GIT_CONFIG_KEY_{slot}"),
                    format!("{driver}.{setting}"),
                );
                command.env(format!("GIT_CONFIG_VALUE_{slot}"), value);
                slot += 1;
            } else {
                command.args(["-c", &format!("{driver}.{setting}={value}")]);
            }
        }
    }
    if slot > 0 {
        command.env("GIT_CONFIG_COUNT", slot.to_string());
        // Both interfaces arrived in Git 2.31. Older Git must reject this option rather than
        // silently ignore the environment pairs. The first generated value is always empty.
        command.arg("--config-env=core.fsmonitor=GIT_CONFIG_VALUE_0");
    }
    Ok(command)
}

/// Files under `root` changed since `base`, relative to `root`, plus untracked files.
///
/// Untracked files are included because a pull request's newly added test file is the single most
/// likely thing a changed-files run is being asked about, and it is not in any diff until it is
/// committed.
///
/// # Errors
///
/// Repository, revision and required-conversion failures are errors here, never an empty result:
///
/// - `root` is not inside a Git repository at all,
/// - the repository is a shallow clone, where `base` may exist as a name but its history does not,
///   so a diff against it is silently wrong rather than absent,
/// - `base` does not resolve to a commit.
/// - Comparing a tracked file requires an executable conversion driver.
///
/// Every one of them would otherwise produce an empty changed set, which filters away every
/// finding and reports a clean run over a repository nobody looked at. That is the exact false
/// clean this module exists to prevent, so each is an operational error (exit 2).
pub fn changed_files_since(root: &Path, base: &str) -> Result<BTreeSet<PathBuf>> {
    let budget = crate::memory::DEFAULT_MEMORY_BUDGET_MIB * 1024 * 1024;
    Ok(changed_files_since_with_budget(root, base, Some(budget))?.paths)
}

/// A complete changed-file scope and its estimated retained path and tree storage.
#[derive(Debug, Default)]
pub struct ChangedFiles {
    /// Paths relative to the analysis root, including untracked files.
    pub paths: BTreeSet<PathBuf>,
    /// Path capacities and ordered-set entry allowances, charged once per distinct member.
    pub retained_bytes: usize,
}

impl ChangedFiles {
    /// Admit one Git path, charging its storage only when it first enters the scope.
    fn admit(&mut self, bytes: &[u8], budget: Option<u64>) -> Result<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        let path = path_from_git_bytes(bytes)?;
        if self.paths.contains(&path) {
            return Ok(());
        }
        // Allow room for the key, spare ordered-set slots and node links even for short names.
        let charge = path.capacity() + 2 * (size_of::<PathBuf>() + size_of::<usize>());
        let retained = self.retained_bytes.saturating_add(charge);
        if budget.is_some_and(|limit| retained as u64 > limit) {
            bail!("--changed-since path listing exceeds the memory budget; raise --max-memory or use --no-memory-cap");
        }
        self.paths.insert(path);
        self.retained_bytes = retained;
        Ok(())
    }
}

/// Stream tracked and untracked path records against a single byte budget.
///
/// # Errors
///
/// Returns the same repository and comparison errors as [`changed_files_since`]. Refuses
/// the whole scope if any record is incomplete or the combined listing exceeds `budget`.
pub fn changed_files_since_with_budget(
    root: &Path,
    base: &str,
    budget: Option<u64>,
) -> Result<ChangedFiles> {
    if base.trim().is_empty() || base.starts_with('-') {
        bail!("invalid --changed-since revision `{}`", terminal_safe(base));
    }
    ensure_git_repository(root, "--changed-since")?;
    ensure_not_shallow(root, "--changed-since")?;
    let commit = resolve_commit(root, base, "--changed-since")?;

    let mut changed = ChangedFiles::default();
    let mut admit = |bytes: &[u8]| changed.admit(bytes, budget);
    listing::visit(
        git_worktree_at(root)?.args([
            "-c",
            "core.quotePath=false",
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--ignore-submodules=dirty",
            "--relative",
            "--name-only",
            "-z",
            "--diff-filter=ACMR",
            &commit,
            "--",
        ]),
        "listing files changed since the --changed-since revision",
        &mut admit,
    )?;
    listing::visit(
        git_at(root).args([
            "-c",
            "core.quotePath=false",
            "ls-files",
            "--others",
            "--exclude-standard",
            "-z",
            "--",
        ]),
        "listing untracked files for --changed-since",
        admit,
    )?;
    Ok(changed)
}

/// Fails with a `{flag}`-named message unless `root` sits inside a Git repository -- the
/// precondition both revision modes share, reported under whichever flag brought the caller
/// here.
fn ensure_git_repository(root: &Path, flag: &str) -> Result<()> {
    let output = git_at(root)
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .context(format!(
            "{flag} needs `git` on PATH, and it could not be run"
        ))?;
    if !output.status.success() {
        bail!(
            "{flag} requires a Git repository, and {} is not inside one: {}",
            root.display(),
            terminal_safe(String::from_utf8_lossy(&output.stderr).trim())
        );
    }
    Ok(())
}

/// Refuses a shallow clone under the caller's flag name: a truncated history makes revision
/// comparisons silently wrong rather than obviously missing.
fn ensure_not_shallow(root: &Path, flag: &str) -> Result<()> {
    let output = git_at(root)
        .args(["rev-parse", "--is-shallow-repository"])
        .output()
        .context("failed to determine whether the repository is a shallow clone")?;
    if !output.status.success() {
        bail!(
            "could not determine whether {} is a shallow clone: {}",
            root.display(),
            terminal_safe(String::from_utf8_lossy(&output.stderr).trim())
        );
    }
    if String::from_utf8_lossy(&output.stdout).trim() == "true" {
        bail!(
            "{flag} cannot be used in a shallow clone: the revision it compares against \
             may be absent or truncated, so the diff would be silently wrong rather than \
             obviously missing. Fetch full history first (in GitHub Actions, \
             `actions/checkout` with `fetch-depth: 0`)."
        );
    }
    Ok(())
}

/// Resolves a user-supplied revision to a full commit id, with the revision never reaching
/// git as an option (`--end-of-options`) and the flag name carried into every failure.
pub(crate) fn resolve_commit(root: &Path, base: &str, flag: &str) -> Result<String> {
    let output = git_at(root)
        .args(["rev-parse", "--verify", "--quiet", "--end-of-options"])
        .arg(format!("{base}^{{commit}}"))
        .output()
        .context(format!("failed to resolve the {flag} revision"))?;
    if !output.status.success() {
        bail!(
            "{flag} revision `{}` does not resolve to a commit in {}",
            terminal_safe(base),
            root.display()
        );
    }
    let oid = String::from_utf8(output.stdout)
        .context("git returned a non-UTF-8 commit id")?
        .trim()
        .to_owned();
    if oid.is_empty() || !oid.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        bail!(
            "git returned an unusable commit id for {flag} revision `{}`",
            terminal_safe(base)
        );
    }
    Ok(oid)
}

#[cfg(unix)]
/// Preserves a NUL-delimited Git path's raw bytes on Unix; `-z` disables quoting.
fn path_from_git_bytes(bytes: &[u8]) -> Result<PathBuf> {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    Ok(PathBuf::from(OsStr::from_bytes(bytes)))
}

/// Converts an unquoted NUL-delimited Git path on non-Unix hosts. Non-UTF-8 names fail the
/// operation explicitly rather than entering the changed-file set through lossy decoding.
#[cfg(not(unix))]
fn path_from_git_bytes(bytes: &[u8]) -> Result<PathBuf> {
    Ok(PathBuf::from(
        std::str::from_utf8(bytes).context("git returned a non-UTF-8 file name")?,
    ))
}

#[cfg(test)]
mod suppression_tests;

#[cfg(test)]
pub(crate) mod tests;
