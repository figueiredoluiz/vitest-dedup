//! Owned hazard values shared by every surface and injection site.
use super::Category;

/// One row of the adversarial matrix: a hostile (or, for `legitimate_unicode`, deliberately benign)
/// value plus everything needed to embed it at any [`Site`] and know what to expect back.
pub(super) struct Hazard {
    /// A short, filename- and JS-identifier-safe label, also used to build a unique marker so a
    /// search for this hazard's content can never accidentally match unrelated report structure
    /// (a bare `"\n"` search would match every other line break in the output; a search for
    /// `"advnewlinebegin\nadvnewlineend"` cannot).
    pub(super) id: &'static str,
    /// The exact scalar content the analyzer extracts, before any sanitizer runs.
    pub(super) decoded: &'static str,
    /// How to spell `decoded` inside a double-quoted JS string literal so the generated fixture
    /// source stays syntactically valid. Identical to `decoded` for every hazard whose content is
    /// legal unescaped inside a JS string; a JS escape sequence for the three that are not (a raw
    /// newline, carriage return, or ESC byte cannot appear literally in a single-line JS string).
    pub(super) js_source_spelling: &'static str,
    pub(super) category: Category,
    /// Whether `decoded` can legally appear in a filename on every platform this suite runs on,
    /// including Windows. `false` means the filename-site tests for this hazard are
    /// `#[cfg(unix)]`-gated; see the module doc's "Skipped combinations" section.
    pub(super) filename_legal_everywhere: bool,
}

pub(super) const HAZARDS: &[Hazard] = &[
    Hazard {
        id: "bidioverride",
        decoded: "\u{202e}",
        js_source_spelling: "\u{202e}",
        category: Category::AlwaysStripped,
        filename_legal_everywhere: true,
    },
    Hazard {
        id: "zerowidthspace",
        decoded: "\u{200b}",
        js_source_spelling: "\u{200b}",
        category: Category::AlwaysStripped,
        filename_legal_everywhere: true,
    },
    Hazard {
        id: "unicodetag",
        decoded: "\u{e0001}",
        js_source_spelling: r"\u{e0001}",
        category: Category::AlwaysStripped,
        filename_legal_everywhere: true,
    },
    Hazard {
        id: "lineseparator",
        decoded: "\u{2028}",
        js_source_spelling: r" ",
        category: Category::AlwaysStripped,
        filename_legal_everywhere: true,
    },
    Hazard {
        id: "paragraphseparator",
        decoded: "\u{2029}",
        js_source_spelling: r" ",
        category: Category::AlwaysStripped,
        filename_legal_everywhere: true,
    },
    Hazard {
        // Arabic number sign, a `Cf` in the Basic Multilingual Plane outside the old ranges.
        id: "arabicnumbersign",
        decoded: "\u{0600}",
        js_source_spelling: r"؀",
        category: Category::AlwaysStripped,
        filename_legal_everywhere: true,
    },
    Hazard {
        id: "mongolianvowelseparator",
        decoded: "\u{180e}",
        js_source_spelling: r"᠎",
        category: Category::AlwaysStripped,
        filename_legal_everywhere: true,
    },
    Hazard {
        // A `Cf` outside the Basic Multilingual Plane and outside the Tags block.
        id: "musicalbeam",
        decoded: "\u{1d173}",
        js_source_spelling: r"\u{1d173}",
        category: Category::AlwaysStripped,
        filename_legal_everywhere: true,
    },
    Hazard {
        id: "newline",
        decoded: "\n",
        js_source_spelling: r"\n",
        category: Category::StructuralWhitespace,
        filename_legal_everywhere: false, // control character, illegal in a Windows filename
    },
    Hazard {
        id: "carriagereturn",
        decoded: "\r",
        js_source_spelling: r"\r",
        category: Category::StructuralWhitespace,
        filename_legal_everywhere: false, // control character, illegal in a Windows filename
    },
    Hazard {
        id: "ansiescape",
        decoded: "\u{1b}[31m",
        js_source_spelling: r"\x1b[31m",
        category: Category::AlwaysStripped,
        filename_legal_everywhere: false, // control character, illegal in a Windows filename
    },
    Hazard {
        id: "scriptclose",
        decoded: "</script>",
        js_source_spelling: "</script>",
        category: Category::LiteralPassthrough,
        filename_legal_everywhere: false, // '<' and '>' are reserved on Windows
    },
    Hazard {
        id: "commentopen",
        decoded: "<!--",
        js_source_spelling: "<!--",
        category: Category::LiteralPassthrough,
        filename_legal_everywhere: false, // '<' is reserved on Windows
    },
    Hazard {
        id: "fingerprintdelimiter",
        // Imitates the fingerprint canonicalization's own delimiter grammar (`<kind:raw>`-shaped).
        // This is here because a fix tested only against the bug it fixed is not tested: the
        // literal-kind encoding closed `true == 'true'` and opened a new collision, where a string
        // containing the delimiter syntax imitates a structure boundary and `['x> <string:y']`
        // fingerprints the same as `['x', 'y']` -- an Error-severity false duplicate created *by*
        // a false-duplicate fix. The value below is what the new encoding made possible, not the
        // bug the fix originally closed.
        decoded: "x> <string:y",
        js_source_spelling: "x> <string:y",
        category: Category::LiteralPassthrough,
        filename_legal_everywhere: false, // '<', '>', and ':' are reserved on Windows
    },
    Hazard {
        id: "workflowcommand",
        decoded: "::error::",
        js_source_spelling: "::error::",
        category: Category::LiteralPassthrough,
        filename_legal_everywhere: false, // ':' is reserved on Windows
    },
    Hazard {
        id: "legitimateunicode",
        decoded: "café-日本語のタイトル",
        js_source_spelling: "café-日本語のタイトル",
        category: Category::MustSurvive,
        filename_legal_everywhere: true,
    },
    Hazard {
        // Each character sits one scalar outside a stripped span, or is a variation selector
        // (`Mn`): U+2027 below the separators, U+202F after the bidi overrides, U+205F before the
        // invisible-operator block, U+FE0F, and U+E0100 after the tags. A stripper that widened
        // by one scalar, or by category, would drop one of them.
        id: "edgeunicode",
        decoded: "a\u{2027}b\u{202f}c\u{205f}d\u{fe0f}e\u{e0100}f",
        js_source_spelling: r"a‧b c d️e\u{e0100}f",
        category: Category::MustSurvive,
        filename_legal_everywhere: true,
    },
];

impl Hazard {
    /// ESC is stripped; its ordinary bracket and color digits remain literal data.
    pub(super) fn stripped_text(&self) -> &str {
        if self.id == "ansiescape" {
            "\u{1b}"
        } else {
            self.decoded
        }
    }
}
