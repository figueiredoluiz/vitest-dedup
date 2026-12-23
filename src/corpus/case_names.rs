//! Comparison names and display titles from proved table rows.

use super::{normal, Normalizer, TestCase};
use crate::lang::Parsed;
use std::collections::HashMap;

pub(super) struct Variants {
    comparison: Option<String>,
    display: Option<String>,
    row: Option<String>,
}

pub(super) struct Names<'a> {
    pub comparison_prefix: Option<&'a [String]>,
    pub display_prefix: Option<&'a [String]>,
    pub pattern: Option<&'a str>,
    pub rows: &'a HashMap<usize, Variants>,
    pub table: bool,
}

impl Names<'_> {
    /// Names consume comparison values, with no fallback to display text.
    pub(super) fn comparison(&self, row: Option<&normal::TableRow>) -> Option<Vec<String>> {
        let mut segments = self.comparison_prefix?.to_vec();
        let pattern = self.pattern?;
        segments.push(if self.table {
            self.rows.get(&row?.index)?.comparison.clone()?
        } else {
            pattern.to_owned()
        });
        Some(segments)
    }

    /// Join a rendered row title with its known display ancestry.
    pub(super) fn display_row(&self, row: &normal::TableRow) -> Option<String> {
        self.pattern?;
        with_display_prefix(
            self.display_prefix,
            self.rows.get(&row.index)?.display.as_deref()?,
        )
    }

    /// Return the row rendering without a suite prefix.
    pub(super) fn rendered_row(&self, row: &normal::TableRow) -> Option<String> {
        self.rows.get(&row.index)?.row.clone()
    }
}

/// Refusal records retain their authored row display, or a single capped marker.
pub(super) struct Refused<'a> {
    pub record: &'a TestCase,
    pub table_rows: Option<&'a [normal::TableRow]>,
    pub names: &'a Names<'a>,
    pub capped: bool,
}

impl Refused<'_> {
    /// Render refused rows, preserving a cap marker unless another refusal takes precedence.
    pub(super) fn records(&self, exclusion: super::Exclusion) -> Vec<TestCase> {
        use super::Exclusion;
        if self.capped {
            let mut marker = self.record.clone();
            if exclusion.reason().is_some() {
                marker.exclusion = Some(exclusion);
                if exclusion == Exclusion::UnprovedTableRow {
                    marker.table_instances = Some(1);
                    marker.iterations = 1;
                }
            }
            return vec![marker];
        }
        let case = |row: Option<&normal::TableRow>| {
            let mut case = self.record.clone();
            case.row = row.map(|row| row.index);
            case.runtime_row = self
                .record
                .runtime_row
                .and_then(|base| base.checked_add(row.map_or(0, |r| r.index)));
            if let Some(title) = row.and_then(|row| self.names.display_row(row)) {
                case.full_title = Some(title);
            }
            if exclusion.keeps_name() {
                case.name = self.names.comparison(row);
            }
            // Vitest marks a test with no callback `todo`, whatever its chain says.
            case.inert |= exclusion == Exclusion::NoCallback;
            case.exclusion = Some(exclusion);
            case
        };
        match self.table_rows {
            None => vec![case(None)],
            Some(rows) => rows.iter().map(|row| case(Some(row))).collect(),
        }
    }
}

/// Join the full display title only when its suite ancestry is known.
pub(super) fn with_display_prefix(prefix: Option<&[String]>, title: &str) -> Option<String> {
    let mut segments = prefix?.to_vec();
    segments.push(title.to_owned());
    Some(segments.join(" > "))
}

/// Render comparison, display, and row labels independently for each known row.
pub(super) fn render_rows(
    parsed: &Parsed,
    normalizer: &mut Normalizer<'_>,
    record: &TestCase,
    modifiers: Option<&normal::Modifiers>,
) -> HashMap<usize, Variants> {
    modifiers
        .and_then(|m| {
            m.rows.as_ref().map(|rows| {
                rows.iter()
                    .map(|row| {
                        let render = |normalizer: &mut Normalizer<'_>, mode| {
                            record.title.as_deref().and_then(|p| {
                                normalizer.render_table_title(parsed, p, row, m.whole_rows, mode)
                            })
                        };
                        (
                            row.index,
                            Variants {
                                comparison: render(
                                    normalizer,
                                    crate::framework::TitleMode::Comparison,
                                ),
                                display: render(normalizer, crate::framework::TitleMode::Display),
                                row: render(normalizer, crate::framework::TitleMode::Row),
                            },
                        )
                    })
                    .collect::<HashMap<_, _>>()
            })
        })
        .unwrap_or_default()
}
