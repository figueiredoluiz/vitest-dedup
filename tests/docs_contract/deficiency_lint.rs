//! Existing deficiency lint contracts, sharing the original fixtures.
use super::*;

// =================================================================================================
// Contract 5: deficiency claims carry a checked-against-code marker.
//
// Pinned because five of one review round's eight findings were the same shape: prose describing
// a defect or gap the implementation no longer has (a superseded hazard entry, two fixture
// header comments, a fixture-index row, and an action.yml/README pair). Nothing short of a human
// re-reading every hazard paragraph against the source ever catches that -- which is exactly what
// let it recur. This contract cannot tell whether a deficiency claim is *true* (that still needs a
// human or the corpus gate); it only makes an unreviewed one impossible to leave lying around
// silently, by requiring an explicit `[status: current]` marker on any sentence that asserts one.
//
// Scope is deliberately narrower than "every doc in the repo": `fixtures/duplicates/` is excluded
// because that corpus is continuously re-proven against the real binary by
// `scripts/check/check-duplicates-corpus.mjs` -- a stale deficiency claim there fails execution,
// not just a missing marker, so adding this check there would just duplicate an existing signal
// (and requires touching a directory this task does not own). The two places genuinely exposed --
// `fixtures/edge/` and friends (demonstrative fixtures nothing executes a verdict against) and
// `docs/vitest-surface/hazards.md`'s prose hazard list -- are exactly where all five findings actually
// lived, and where a false claim can otherwise sit unreviewed indefinitely.
//
// The phrase list is intentionally a subset of the obvious candidates: "silently" was tried and
// dropped because two *correct*, still-current hazards (`.sequential`'s removal, non-literal
// `.each` tables) use it to describe what a bad implementation would do, not what this one
// currently does -- it would have forced markers onto true statements, which is the false-positive
// noise this mechanism must stay under to avoid being disabled or ignored.
// =================================================================================================

const DEFICIENCY_PHRASES: &[&str] = &[
    "extractor gap",
    "not recognized",
    "false duplicate",
    "this version does not",
];

const CURRENT_STATUS_MARKER: &str = "[status: current]";

/// Lowercases and strips markdown emphasis (`` ` `` and `*`) and hyphens, so a phrase written as
/// `` **false-`duplicate-test`** `` or `KNOWN EXTRACTOR GAP` is found the same as its plain-text
/// spelling.
fn normalize_for_phrase_match(text: &str) -> String {
    text.to_lowercase().replace(['`', '*', '-'], " ")
}

/// Returns the first deficiency phrase found in `normalized` (already run through
/// [`normalize_for_phrase_match`]), or `None`.
fn find_deficiency_phrase(normalized: &str) -> Option<&'static str> {
    DEFICIENCY_PHRASES
        .iter()
        .find(|phrase| normalized.contains(*phrase))
        .copied()
}

/// A unit of prose to check: `location` names it for the failure message, `text` is the content to
/// scan.
struct DeficiencySite {
    location: String,
    text: String,
}

/// Recursively collects JavaScript and TypeScript fixtures under `root`, except `duplicates`
/// directly under `fixtures/` (see this section's module doc for why that corpus is out of scope).
fn fixture_source_files_excluding_duplicates(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    /// Collect TypeScript fixture paths recursively while excluding directories named
    /// duplicates.
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(dir)
            .unwrap_or_else(|error| panic!("could not read directory {}: {error}", dir.display()))
        {
            let path = entry.unwrap().path();
            if path.is_dir() {
                if path.file_name().and_then(|n| n.to_str()) == Some("duplicates") {
                    continue;
                }
                walk(&path, out);
            } else if matches!(
                path.extension().and_then(|e| e.to_str()),
                Some("ts" | "tsx" | "mts" | "cts" | "js" | "mjs" | "cjs")
            ) {
                out.push(path);
            }
        }
    }
    walk(root, &mut out);
    out
}

/// Read the leading line/block comment header without interpreting fixture code.
fn fixture_header_comment(path: &Path) -> String {
    let content = fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("could not read {}: {error}", path.display()));
    leading_fixture_comment(&content)
}

/// Retain comments and their line boundaries; the first code token ends the header.
fn leading_fixture_comment(content: &str) -> String {
    let mut header = String::new();
    let normalized = content.replace("\r\n", "\n");
    let mut remaining = normalized.trim_start();
    while !remaining.is_empty() {
        let (comment, tail) = if remaining.starts_with("//") {
            remaining.split_once('\n').unwrap_or((remaining, ""))
        } else if remaining.starts_with("/*") {
            remaining.split_once("*/").unwrap_or((remaining, ""))
        } else {
            break;
        };
        header.push_str(comment);
        if !comment.ends_with('\n') {
            header.push('\n');
        }
        remaining = tail.trim_start();
    }
    header
}

/// True if `line` opens a top-level numbered list item (`"11. ..."`, no leading indentation) --
/// as opposed to an indented continuation line belonging to the previous item.
fn is_top_level_numbered_item(line: &str) -> bool {
    if line.starts_with(char::is_whitespace) {
        return false;
    }
    let mut chars = line.chars();
    let mut saw_digit = false;
    loop {
        match chars.next() {
            Some(c) if c.is_ascii_digit() => saw_digit = true,
            Some('.') => break,
            _ => return false,
        }
    }
    saw_digit && chars.next() == Some(' ')
}

/// Splits `docs/vitest-surface/hazards.md`'s "Extraction hazards, ranked" numbered list into one
/// `DeficiencySite` per item (starting line number folded into `location`), by walking lines from
/// the section header to the next `## ` heading or `---` divider.
///
/// Panics naming what it expected if the section header cannot be found or the list turns out to
/// have zero items -- the same "loud failure on reformat" discipline [`parse_table`] uses, so a
/// heading rename doesn't silently stop this contract from checking anything.
fn hazard_sites(doc: &str) -> Vec<DeficiencySite> {
    const HEADER: &str = "# Extraction hazards, ranked";
    let lines: Vec<&str> = doc.lines().collect();
    let start = lines
        .iter()
        .position(|line| line.trim() == HEADER)
        .unwrap_or_else(|| {
            panic!(
                "could not find the \"{HEADER}\" section in docs/vitest-surface/hazards.md -- either it \
                 was renamed (update hazard_sites in tests/docs_contract.rs) or removed (in which \
                 case this contract's target moved and needs a maintainer decision)"
            )
        });

    let mut sites = Vec::new();
    let mut current: Option<(usize, String)> = None;
    for (index, line) in lines.iter().enumerate().skip(start + 1) {
        let trimmed = line.trim();
        if trimmed.starts_with("## ") || trimmed == "---" {
            break;
        }
        if is_top_level_numbered_item(line) {
            if let Some((start_line, text)) = current.take() {
                sites.push(DeficiencySite {
                    location: format!("docs/vitest-surface/hazards.md:{start_line}"),
                    text,
                });
            }
            current = Some((index + 1, line.to_string()));
        } else if let Some((_, text)) = current.as_mut() {
            text.push('\n');
            text.push_str(line);
        }
    }
    if let Some((start_line, text)) = current.take() {
        sites.push(DeficiencySite {
            location: format!("docs/vitest-surface/hazards.md:{start_line}"),
            text,
        });
    }

    assert!(
        !sites.is_empty(),
        "found the \"{HEADER}\" heading but parsed zero numbered items -- the list's format \
         probably changed; update is_top_level_numbered_item/hazard_sites in \
         tests/docs_contract.rs"
    );
    sites
}

/// Require an explicit review marker; this is a prose lint, not a runtime truth oracle.
#[test]
fn deficiency_claims_carry_an_explicit_review_marker() {
    let mut sites: Vec<DeficiencySite> = hazard_sites(VITEST_SURFACE_HAZARDS);

    let fixtures_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures");
    for path in fixture_source_files_excluding_duplicates(&fixtures_root) {
        let text = fixture_header_comment(&path);
        if text.is_empty() {
            continue;
        }
        sites.push(DeficiencySite {
            location: path.display().to_string(),
            text,
        });
    }

    let unmarked: Vec<String> = sites
        .iter()
        .filter_map(|site| {
            let normalized = normalize_for_phrase_match(&site.text);
            let phrase = find_deficiency_phrase(&normalized)?;
            if normalized.contains(&normalize_for_phrase_match(CURRENT_STATUS_MARKER)) {
                return None;
            }
            Some(format!(
                "  {}: asserts a deficiency (matched {phrase:?}) without a `{CURRENT_STATUS_MARKER}` \
                 marker",
                site.location
            ))
        })
        .collect();

    assert!(
        unmarked.is_empty(),
        "found deficiency claim(s) with no `{CURRENT_STATUS_MARKER}` review marker -- this is the failure mode \
         behind five stale-documentation review findings (prose describing a defect or gap the \
         code no longer has). Either the claim is still true (add `{CURRENT_STATUS_MARKER}` plus \
         a one-line justification once verified against the code) or it is stale (fix the prose \
         instead):\n{}",
        unmarked.join("\n")
    );
}

/// A hazard's fixture ID must identify an owned case that the existing recall gate executes.
#[test]
fn hazard_deficiencies_name_owned_recall_cases() {
    #[derive(serde::Deserialize)]
    struct Manifest {
        cases: Vec<Case>,
    }
    #[derive(serde::Deserialize)]
    struct Case {
        name: String,
        path: String,
    }
    // Titles intentionally include lone UTF-16 surrogates. Deserialize only the metadata this
    // prose lint needs, leaving runtime text to the existing JavaScript manifest owner.
    let manifest: Manifest = serde_json::from_str(RECALL_MANIFEST).unwrap();
    let cases = manifest.cases;
    assert!(!cases.is_empty());
    let claimed: Vec<_> = hazard_sites(VITEST_SURFACE_HAZARDS)
        .into_iter()
        .filter(|site| find_deficiency_phrase(&normalize_for_phrase_match(&site.text)).is_some())
        .collect();
    assert!(!claimed.is_empty(), "no hazard claims were checked");
    for site in claimed {
        let ids: Vec<_> = site
            .text
            .split("[fixture: ")
            .skip(1)
            .map(|tail| tail.split_once(']').expect("unterminated fixture ID").0)
            .collect();
        assert!(
            !ids.is_empty(),
            "{} needs an owned recall fixture ID",
            site.location
        );
        for id in ids {
            let case = cases
                .iter()
                .find(|case| case.name == id)
                .unwrap_or_else(|| panic!("{}: unknown recall fixture {id}", site.location));
            let path = &case.path;
            assert!(
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("fixtures/recall")
                    .join(path)
                    .exists(),
                "missing recall case {id}"
            );
        }
    }
}

/// Header lint reaches each source extension and block comments without reading later code.
#[test]
fn fixture_header_scope_keeps_comments_and_excludes_code() {
    let root = tempfile::tempdir().unwrap();
    for extension in ["ts", "tsx", "mts", "cts", "js", "mjs", "cjs"] {
        fs::write(
            root.path().join(format!("case.{extension}")),
            "/* extractor gap */\n// current\nconst x = '// not a header';",
        )
        .unwrap();
    }
    fs::create_dir(root.path().join("duplicates")).unwrap();
    fs::write(root.path().join("duplicates/ignored.ts"), "// ignored").unwrap();
    fs::write(root.path().join("ignored.json"), "{}").unwrap();
    let files = fixture_source_files_excluding_duplicates(root.path());
    assert_eq!(files.len(), 7);
    for file in files {
        let header = fixture_header_comment(&file);
        assert!(header.contains("extractor gap") && header.contains("// current"));
        assert!(!header.contains("not a header"));
    }
    assert_eq!(
        leading_fixture_comment("/* first */ const code = 1;\n// later"),
        "/* first \n"
    );
    assert_eq!(
        leading_fixture_comment("\n// first\nconst x = 1;\n// later"),
        "// first\n"
    );
}

/// The complete leading comment sequence is checked, including adjacent comment tokens.
#[test]
fn adjacent_header_comments_retain_claims_and_stop_at_the_first_code_token() {
    for source in [
        "/* license */ // extractor gap\nconst code = 1;",
        "/* license */ /* extractor gap */ const code = 1;",
        "/* license\n */ /* next */ // extractor gap\nconst code = 1;",
        "\r\n /* license */\r\n /* next */ // extractor gap\r\nconst code = 1;",
        "/* unterminated extractor gap",
    ] {
        let header = leading_fixture_comment(source);
        assert_eq!(
            find_deficiency_phrase(&normalize_for_phrase_match(&header)),
            Some("extractor gap"),
            "{source:?}: {header:?}"
        );
        assert!(!header.contains("const code"), "{source:?}: {header:?}");
    }
    for source in [
        "/* license */ const code = '// extractor gap';",
        "/* license */ /* next */ const code = 1; // extractor gap",
        "// license\nconst code = 1;\n/* extractor gap */",
    ] {
        let header = leading_fixture_comment(source);
        assert_eq!(
            find_deficiency_phrase(&normalize_for_phrase_match(&header)),
            None,
            "{source:?}: {header:?}"
        );
        assert!(header.contains("license"), "{source:?}: {header:?}");
    }
}
