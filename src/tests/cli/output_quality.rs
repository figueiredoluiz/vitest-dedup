//! Output-prefix fallbacks and native color support through the CLI's existing owners.
use super::*;

/// A filename-less prefix uses the documented fallback; dotted stems retain their spelling.
#[test]
fn output_prefixes_keep_fallback_names_and_existing_dots() {
    for prefix in [
        Path::new(""),
        Path::new("."),
        Path::new(std::path::MAIN_SEPARATOR_STR),
    ] {
        assert_eq!(
            report_path(prefix, "json"),
            prefix.join("vitest-dedup.json")
        );
    }
    assert_eq!(
        report_path(Path::new("report.v1"), "html"),
        Path::new("report.v1.html")
    );
}

/// Unix terminals need no console mutation, and the actual adapter retains the enabled policy.
#[cfg(unix)]
#[test]
fn an_eligible_unix_terminal_uses_the_real_ansi_adapter() {
    assert!(terminal_color_enabled(true, None, enable_stdout_ansi));
    assert!(!terminal_color_enabled(false, None, || panic!(
        "pipe must bypass console setup"
    )));
}
