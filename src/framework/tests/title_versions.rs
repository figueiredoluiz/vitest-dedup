//! Recorded title expectations across the measured Vitest majors.

use crate::framework::vitest::DIALECT;
use crate::framework::{Formatting, TitleMode, TitleValue};
use serde_json::{json, Value};
use std::collections::HashMap;

type Case = (&'static str, Value, Option<String>, Option<String>);

/// Supply the same value as both a positional argument and the named field `v`.
fn render(pattern: &str, value: Value, mode: TitleMode, formatting: Formatting) -> Option<String> {
    let fields = HashMap::from([("v".to_owned(), TitleValue::Json(value.clone()))]);
    (DIALECT.render_values)(
        pattern,
        &[Some(TitleValue::Json(value))],
        Some(&fields),
        0,
        mode,
        formatting,
    )
}

/// Render a comparable name using one major's formatting.
fn comparison(pattern: &str, value: Value, formatting: Formatting) -> Option<String> {
    render(pattern, value, TitleMode::Comparison, formatting)
}

/// Construct the repeated text used around the measured display limit.
fn a(n: usize) -> String {
    "a".repeat(n)
}

/// String escaping and positional fields keep their recorded spellings on each major.
fn text_cases() -> [Case; 7] {
    [
        (
            "n $v",
            json!("abc"),
            Some("n abc".to_owned()),
            Some("n 'abc'".to_owned()),
        ),
        (
            "$v",
            json!("it's"),
            Some("it's".to_owned()),
            Some(r"'it\'s'".to_owned()),
        ),
        (
            "$v",
            json!("a\nb\u{8}\u{1}"),
            Some("a\nb\u{8}\u{1}".to_owned()),
            Some("'a\\nb\\b\\u0001'".to_owned()),
        ),
        (
            "$v",
            json!("\u{7f}\u{ad}\u{2028}"),
            Some("\u{7f}\u{ad}\u{2028}".to_owned()),
            Some("'\\u007f\\u00ad\\u2028'".to_owned()),
        ),
        (
            "$v",
            json!("\u{feff}\u{fffd}fffd\u{fffd}d800"),
            Some("\u{feff}\u{fffd}fffd\u{fffd}d800".to_owned()),
            Some("'\\ufeff\\ufffd\u{fffd}d800'".to_owned()),
        ),
        (
            "$v",
            json!("a\\b\u{a0}\u{ac}\u{200b}\u{2030}😀"),
            Some("a\\b\u{a0}\u{ac}\u{200b}\u{2030}😀".to_owned()),
            Some("'a\\b\u{a0}\u{ac}\u{200b}\u{2030}😀'".to_owned()),
        ),
        (
            "$0",
            json!("x"),
            Some("x".to_owned()),
            Some("'x'".to_owned()),
        ),
    ]
}

/// Primitive values and percent directives retain the same per-major controls.
fn primitive_cases() -> [Case; 6] {
    [
        ("$v", json!(0), Some("0".to_owned()), Some("+0".to_owned())),
        ("%o", json!(0), Some("0".to_owned()), Some("+0".to_owned())),
        (
            "$v",
            json!(true),
            Some("true".to_owned()),
            Some("true".to_owned()),
        ),
        (
            "$v",
            json!(42),
            Some("42".to_owned()),
            Some("42".to_owned()),
        ),
        (
            "%s",
            json!("abc"),
            Some("abc".to_owned()),
            Some("abc".to_owned()),
        ),
        (
            "%d",
            json!(null),
            Some("0".to_owned()),
            Some("0".to_owned()),
        ),
    ]
}

/// Quoted, 38 units fill the limit; 39 pass it, so no name is proved on Vitest 4.
fn length_cases() -> [Case; 3] {
    [
        (
            "$v",
            json!(a(38)),
            Some(a(38)),
            Some(format!("'{}'", a(38))),
        ),
        ("$v", json!(a(39)), Some(a(39)), None),
        ("$v", json!(a(41)), None, None),
    ]
}

/// Check every measured and uncertain formatting state for one unchanged case.
fn check_major_case(case: Case) {
    let (pattern, value, five, four) = case;
    assert_eq!(
        comparison(pattern, value.clone(), Formatting::Vitest5),
        five,
        "{pattern} {value} on 5"
    );
    assert_eq!(
        comparison(pattern, value.clone(), Formatting::Vitest4),
        four,
        "{pattern} {value} on 4"
    );
    // Vitest 3.0 leaves a positional `$0` literal and 3.1 substitutes it.
    let three = if pattern == "$0" { None } else { four.clone() };
    assert_eq!(
        comparison(pattern, value.clone(), Formatting::Vitest3),
        three,
        "{pattern} {value} on 3"
    );
    let agreed = if five == four { five.clone() } else { None };
    assert_eq!(
        comparison(pattern, value.clone(), Formatting::Unknown),
        agreed,
        "{pattern} {value} unknown"
    );
    assert_eq!(
        comparison(pattern, value.clone(), Formatting::Unmeasured),
        None,
        "{pattern} {value} unmeasured"
    );
}

/// `$` and `%o` titles as each major collected them (Vitest 3.2.7, 4.1.12, 5.1.0): 4 and 3 quote and
/// escape strings through `inspect` and spell `0` as `+0`, except a positional `$0`, which 3.0
/// leaves literal; an unknown major proves only titles every major renders alike, and an
/// unmeasured one none with a substitution.
#[test]
fn titles_render_as_each_major_collects_them() {
    let cases = text_cases()
        .into_iter()
        .chain(primitive_cases())
        .chain(length_cases());
    let mut checked = 0;
    for case in cases {
        check_major_case(case);
        checked += 1;
    }
    assert_eq!(checked, 16);
    assert_eq!(
        comparison("plain", json!(1), Formatting::Unmeasured),
        Some("plain".to_owned())
    );
}

/// The measured cut is `'`, 37 units, `…'`; crossing an escape remains refused.
#[test]
fn display_cuts_preserve_escape_boundaries() {
    for n in [39, 41] {
        assert_eq!(
            render("$v", json!(a(n)), TitleMode::Display, Formatting::Vitest4),
            Some(format!("'{}…'", a(37)))
        );
    }
    assert_eq!(
        render(
            "$v",
            json!(format!("{}'", a(40))),
            TitleMode::Display,
            Formatting::Vitest4
        ),
        None
    );
    assert_eq!(
        render(
            "$v",
            json!(format!("{}é", a(40))),
            TitleMode::Display,
            Formatting::Vitest4
        ),
        None
    );
}
