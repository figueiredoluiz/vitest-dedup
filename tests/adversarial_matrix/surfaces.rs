//! Exhaustive reporter and sanitization expectations used by the actual matrix.
use super::ReporterKind;

/// What the output-safety contract (`docs/reports/safety.md`) promises for a hazard's raw content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Category {
    /// Stripped by every sanitizer, unconditionally: bidirectional overrides, invisible
    /// formatting characters, and other control characters (the ANSI escape byte among them).
    /// Must not appear anywhere, in any surface, decoded or raw -- there is no representation in
    /// which this content is meant to survive.
    AlwaysStripped,
    /// Structural whitespace (`\n`, `\r`): `src/reporters/shared.rs`'s `sanitize` strips it for
    /// the terminal reporter and for stderr (both go through `terminal_safe`, which never keeps
    /// whitespace), because a raw newline there would forge an extra report line. Every
    /// structured/escaped surface (JSON, JSONL, the HTML JSON island) preserves it as *data*
    /// instead, since JSON's own escaping represents it without letting it forge new structure.
    StructuralWhitespace,
    /// Ordinary printable text with no stripping rule at all: the fingerprint-delimiter lookalike,
    /// `</script>`, `<!--`, and the workflow-command lookalike. Every reporter's sanitizer only
    /// strips control/ANSI/bidi/invisible characters, never plain text, so this survives
    /// byte-for-byte everywhere as inert data -- except the HTML file must not let it survive
    /// *unescaped* in the raw page when it contains an HTML-special character, which is checked
    /// separately (see [`assert_html_raw_escaping`]).
    LiteralPassthrough,
    /// Legitimate non-ASCII content (CJK, accented Latin) that must survive unmangled everywhere.
    /// The positive control: a matrix that strips everything would pass every hostile-value test
    /// above while silently failing this one.
    MustSurvive,
}

/// The three places repository-controlled text enters the pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Site {
    /// A `test(...)`/`it(...)` title.
    TestTitle,
    /// A `describe(...)` title, joined into `TestCase::full_title` with `" > "`.
    DescribeTitle,
    /// The test file's own filename.
    Filename,
}

/// Every output surface this binary has. See the module doc for how adding a variant here is
/// caught at compile time rather than silently skipped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Surface {
    TerminalStdout,
    JsonlStdout,
    JsonFile,
    HtmlFile,
    SarifFile,
    /// Not backed by a [`ReporterKind`] -- diagnostics printed by `src/main.rs` outside any
    /// reporter (a skip reason, a parse-diagnostic tally, an unresolved-context count).
    StderrDiagnostics,
}

/// Maps a real, implemented reporter onto the surface that exercises it.
///
/// Exhaustive over [`ReporterKind`] itself with no wildcard arm -- see the module doc's "How this
/// fails closed" section. This is the load-bearing function for the file's central claim: it does
/// not merely describe today's reporters, it is the reason a new one can never go unacknowledged
/// -- as `ReporterKind::Sarif` could not when it was added.
pub(super) fn surface_for_reporter(kind: ReporterKind) -> Surface {
    match kind {
        ReporterKind::Terminal => Surface::TerminalStdout,
        ReporterKind::Jsonl => Surface::JsonlStdout,
        ReporterKind::Json => Surface::JsonFile,
        ReporterKind::Html => Surface::HtmlFile,
        ReporterKind::Sarif => Surface::SarifFile,
    }
}

/// Whether a hazard of the given [`Category`] is expected to survive (appear, in some decoded
/// form) on the given [`Surface`].
///
/// Exhaustive over `(Category, Surface)` with no wildcard arm on either axis -- adding a
/// [`Category`] or a [`Surface`] variant makes this stop compiling, which is exactly the second
/// half of the "fails closed" mechanism described in the module doc. `HtmlFile`'s entry here
/// describes only the *decoded* value (read back out of the JSON island); whether the same content
/// is also allowed to appear **unescaped** in the raw page bytes is a separate, stricter question
/// answered by [`assert_html_raw_escaping`], because HTML is the one surface where "present as
/// data" and "safe to render" are not the same thing.
pub(super) fn expected_survive(category: Category, surface: Surface) -> bool {
    match category {
        Category::AlwaysStripped => match surface {
            Surface::TerminalStdout
            | Surface::StderrDiagnostics
            | Surface::JsonlStdout
            | Surface::JsonFile
            | Surface::HtmlFile
            | Surface::SarifFile => false,
        },
        Category::StructuralWhitespace => match surface {
            Surface::TerminalStdout | Surface::StderrDiagnostics => false,
            Surface::JsonlStdout | Surface::JsonFile | Surface::HtmlFile | Surface::SarifFile => {
                true
            }
        },
        Category::LiteralPassthrough => match surface {
            Surface::TerminalStdout
            | Surface::StderrDiagnostics
            | Surface::JsonlStdout
            | Surface::JsonFile
            | Surface::HtmlFile
            | Surface::SarifFile => true,
        },
        Category::MustSurvive => match surface {
            Surface::TerminalStdout
            | Surface::StderrDiagnostics
            | Surface::JsonlStdout
            | Surface::JsonFile
            | Surface::HtmlFile
            | Surface::SarifFile => true,
        },
    }
}
