//! color CLI unit contracts.
use super::*;

/// Every TTY/NO_COLOR combination follows the same policy as CukeDedup.
#[test]
fn terminal_color_requires_tty_and_respects_no_color() {
    use std::ffi::OsStr;
    for (value, allows_color) in [(None, true), (Some(""), true), (Some("0"), false)] {
        assert_eq!(
            terminal_color_enabled(true, value.map(OsStr::new), || true),
            allows_color
        );
        assert!(!terminal_color_enabled(
            false,
            value.map(OsStr::new),
            || true
        ));
    }
}

/// A console that cannot process ANSI must use plain output even when it is a TTY.
#[test]
fn terminal_color_falls_back_when_ansi_cannot_be_enabled() {
    use std::ffi::OsStr;
    for is_terminal in [false, true] {
        for (value, allows_color) in [(None, true), (Some(""), true), (Some("1"), false)] {
            for ansi_available in [false, true] {
                let mut attempted = false;
                let color = terminal_color_enabled(is_terminal, value.map(OsStr::new), || {
                    attempted = true;
                    ansi_available
                });
                assert_eq!(attempted, is_terminal && allows_color);
                assert_eq!(color, is_terminal && allows_color && ansi_available);
            }
        }
    }
}
