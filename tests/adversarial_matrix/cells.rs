//! The matrix invokes the same owner for each declared cell.
use super::*;

/// Cross-checks every hazard's `filename_legal_everywhere` flag against its own `decoded` content,
/// so the flag (which drives whether this file even attempts to write a hostile filename) cannot
/// silently drift from reality the way `docs/reports/safety.md`'s output-safety contract is not allowed
/// to drift from the reporters' actual behavior. Reserved characters cover both Windows'
/// restrictions (`< > : " \ | ? *`) and the one restriction every platform shares: `/` as a path
/// separator, which is what made `</script>` unusable as a filename fragment at all (see the
/// comment on the `scriptclose` hazard below) rather than merely Windows-unsafe.

#[test]
fn filename_unsafe_hazards_are_consistently_flagged() {
    for hazard in HAZARDS {
        let has_reserved_character = hazard.decoded.chars().any(|character| {
            character.is_control()
                || matches!(
                    character,
                    '/' | '<' | '>' | ':' | '"' | '\\' | '|' | '?' | '*'
                )
        });
        assert_eq!(
            hazard.filename_legal_everywhere,
            !has_reserved_character,
            "hazard {:?}: filename_legal_everywhere={} but decoded={:?} {} a reserved or control \
             character -- the flag and the content disagree",
            hazard.id,
            hazard.filename_legal_everywhere,
            hazard.decoded,
            if has_reserved_character {
                "contains"
            } else {
                "does not contain"
            }
        );
    }
}

#[test]
fn every_reporter_kind_maps_to_a_surface() {
    let surfaces = ReporterKind::value_variants()
        .iter()
        .map(|&kind| surface_for_reporter(kind))
        .collect::<Vec<_>>();
    assert_eq!(surfaces.len(), 5);
    for expected in [
        Surface::TerminalStdout,
        Surface::JsonlStdout,
        Surface::JsonFile,
        Surface::HtmlFile,
        Surface::SarifFile,
    ] {
        assert_eq!(
            surfaces
                .iter()
                .filter(|&&surface| surface == expected)
                .count(),
            1
        );
    }
}

// =================================================================================================
// The matrix, one #[test] per (hazard, site) cell group so `cargo test`'s pass count is a real,
// legible measure of coverage rather than one opaque function hiding forty-odd assertions.
// =================================================================================================

macro_rules! title_site_tests {
    ($hazard_id:expr, $title_fn:ident, $describe_fn:ident) => {
        #[test]
        fn $title_fn() {
            run_cell(hazard($hazard_id), Site::TestTitle);
        }

        #[test]
        fn $describe_fn() {
            run_cell(hazard($hazard_id), Site::DescribeTitle);
        }
    };
}

macro_rules! filename_site_tests {
    ($hazard_id:expr, $filename_fn:ident, $stderr_fn:ident) => {
        #[test]
        fn $filename_fn() {
            run_cell(hazard($hazard_id), Site::Filename);
        }

        #[test]
        fn $stderr_fn() {
            run_filename_stderr_cell(hazard($hazard_id));
        }
    };
}

// --- bidi override --------------------------------------------------------------------------
title_site_tests!(
    "bidioverride",
    bidi_override_in_test_title,
    bidi_override_in_describe_title
);
filename_site_tests!(
    "bidioverride",
    bidi_override_in_filename,
    bidi_override_filename_reaches_stderr
);

// --- zero-width space ------------------------------------------------------------------------
title_site_tests!(
    "zerowidthspace",
    zero_width_space_in_test_title,
    zero_width_space_in_describe_title
);
filename_site_tests!(
    "zerowidthspace",
    zero_width_space_in_filename,
    zero_width_space_filename_reaches_stderr
);

// --- Unicode tag character (U+E0001) ---------------------------------------------------------
title_site_tests!(
    "unicodetag",
    unicode_tag_in_test_title,
    unicode_tag_in_describe_title
);
filename_site_tests!(
    "unicodetag",
    unicode_tag_in_filename,
    unicode_tag_filename_reaches_stderr
);

// --- line and paragraph separators, other format characters --------------------------------------
title_site_tests!(
    "lineseparator",
    line_separator_in_test_title,
    line_separator_in_describe_title
);
filename_site_tests!(
    "lineseparator",
    line_separator_in_filename,
    line_separator_filename_reaches_stderr
);
title_site_tests!(
    "paragraphseparator",
    paragraph_separator_in_test_title,
    paragraph_separator_in_describe_title
);
filename_site_tests!(
    "paragraphseparator",
    paragraph_separator_in_filename,
    paragraph_separator_filename_reaches_stderr
);
title_site_tests!(
    "arabicnumbersign",
    arabic_number_sign_in_test_title,
    arabic_number_sign_in_describe_title
);
filename_site_tests!(
    "arabicnumbersign",
    arabic_number_sign_in_filename,
    arabic_number_sign_filename_reaches_stderr
);
title_site_tests!(
    "mongolianvowelseparator",
    mongolian_vowel_separator_in_test_title,
    mongolian_vowel_separator_in_describe_title
);
filename_site_tests!(
    "mongolianvowelseparator",
    mongolian_vowel_separator_in_filename,
    mongolian_vowel_separator_filename_reaches_stderr
);
title_site_tests!(
    "musicalbeam",
    musical_beam_in_test_title,
    musical_beam_in_describe_title
);
filename_site_tests!(
    "musicalbeam",
    musical_beam_in_filename,
    musical_beam_filename_reaches_stderr
);
title_site_tests!(
    "edgeunicode",
    edge_unicode_survives_in_test_title,
    edge_unicode_survives_in_describe_title
);
filename_site_tests!(
    "edgeunicode",
    edge_unicode_survives_in_filename,
    edge_unicode_survives_in_stderr
);

// --- newline ------------------------------------------------------------------------------------
title_site_tests!("newline", newline_in_test_title, newline_in_describe_title);
// Filename site: a raw newline byte is creatable in a filename on macOS/Linux but not Windows
// (the practical constraint the task description names explicitly), so these are Unix-only.
#[cfg(unix)]
filename_site_tests!(
    "newline",
    newline_in_filename,
    newline_filename_reaches_stderr
);

// --- carriage return ------------------------------------------------------------------------------------
title_site_tests!(
    "carriagereturn",
    carriage_return_in_test_title,
    carriage_return_in_describe_title
);
#[cfg(unix)]
filename_site_tests!(
    "carriagereturn",
    carriage_return_in_filename,
    carriage_return_filename_reaches_stderr
);

// --- ANSI escape --------------------------------------------------------------------------------
title_site_tests!(
    "ansiescape",
    ansi_escape_in_test_title,
    ansi_escape_in_describe_title
);
// Filename site: the raw ESC byte is a control character, creatable in a filename on macOS/Linux
// but not Windows -- same constraint as newline/carriage-return above.
#[cfg(unix)]
filename_site_tests!(
    "ansiescape",
    ansi_escape_in_filename,
    ansi_escape_filename_reaches_stderr
);

// --- </script> lookalike --------------------------------------------------------------------------
title_site_tests!(
    "scriptclose",
    script_close_in_test_title,
    script_close_in_describe_title
);
// Filename site: skipped on *every* platform, not just Windows. `</script>` contains a literal
// '/', which `Path::join` treats as a path separator on Unix -- `dir.join("adv...</script>...")`
// would create a nested, mostly-nonexistent directory instead of a single hostile filename. This
// is exactly the "a path separator in a filename" impossible combination the task description
// calls out by name; '<' and '>' would additionally make it illegal on Windows even if the slash
// were not a problem.

// --- <!-- lookalike -----------------------------------------------------------------------------
title_site_tests!(
    "commentopen",
    comment_open_in_test_title,
    comment_open_in_describe_title
);
// Filename site: '<' is reserved on Windows.
#[cfg(unix)]
filename_site_tests!(
    "commentopen",
    comment_open_in_filename,
    comment_open_filename_reaches_stderr
);

// --- fingerprint-delimiter-grammar lookalike -----------------------------------------------------
title_site_tests!(
    "fingerprintdelimiter",
    fingerprint_delimiter_in_test_title,
    fingerprint_delimiter_in_describe_title
);
// Filename site: '<', '>', and ':' are all reserved on Windows.
#[cfg(unix)]
filename_site_tests!(
    "fingerprintdelimiter",
    fingerprint_delimiter_in_filename,
    fingerprint_delimiter_filename_reaches_stderr
);

// --- workflow-command lookalike -------------------------------------------------------------------
title_site_tests!(
    "workflowcommand",
    workflow_command_in_test_title,
    workflow_command_in_describe_title
);
// Filename site: ':' is reserved on Windows (drive letters, alternate data streams).
#[cfg(unix)]
filename_site_tests!(
    "workflowcommand",
    workflow_command_in_filename,
    workflow_command_filename_reaches_stderr
);

// --- legitimate Unicode: the positive control ------------------------------------------------
title_site_tests!(
    "legitimateunicode",
    legitimate_unicode_survives_in_test_title,
    legitimate_unicode_survives_in_describe_title
);
filename_site_tests!(
    "legitimateunicode",
    legitimate_unicode_survives_in_filename,
    legitimate_unicode_survives_in_stderr
);

// ---------------------------------------------------------------------------
// The invariant that makes workflow-command passthrough safe
// ---------------------------------------------------------------------------

/// Untrusted content must never begin a physical line of stdout or stderr.
///
/// This matrix showed that `::error::` and similar workflow-command syntax pass through the
/// terminal and stderr surfaces unmodified. That is not currently exploitable, because GitHub
/// Actions only parses a workflow command when `::` starts a line, and every site that
/// interpolates a title or a path is preceded by fixed structural text.
///
/// But that safety was an accident of formatting, not a property anyone had stated or checked. A
/// reporter reflowing its lines, or a consumer stripping the indent (`jq -r`, a log-processing
/// step), would silently remove it.
///
/// This test makes it an invariant. It does not assert that `::error::` is stripped — the
/// output-safety contract in `docs/reports/safety.md` deliberately does not promise that, since the text
/// is legitimate content in a test title. It asserts the weaker, sufficient, and actually-relied-on
/// property: whatever the content, it never lands at column zero.
#[test]
fn untrusted_content_never_begins_a_line_of_terminal_or_stderr_output() {
    let dir = tempfile::tempdir().unwrap();
    // A title that is itself a workflow command, with no leading whitespace of its own.
    fs::write(
        dir.path().join("hostile.test.ts"),
        "import { test, expect } from 'vitest'\n\
         test('::error::forged', () => { expect(1).toBe(1) })\n\
         test('::error::forged again', () => { expect(1).toBe(1) })\n",
    )
    .unwrap();

    let output = Command::cargo_bin("vitest-dedup")
        .unwrap()
        .arg(dir.path())
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stdout).contains("::error::forged"));
    for (stream, bytes) in [("stdout", &output.stdout), ("stderr", &output.stderr)] {
        let text = String::from_utf8_lossy(bytes);
        for (index, line) in text.lines().enumerate() {
            assert!(
                !line.starts_with("::"),
                "{stream} line {index} begins with `::`, which GitHub Actions parses as a \
                 workflow command: {line:?}. Untrusted content must never reach column zero; if a \
                 report format changed, this invariant needs restoring or the output-safety \
                 contract in docs/reports/safety.md needs to promise stripping instead."
            );
        }
    }
}
