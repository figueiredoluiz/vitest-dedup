//! Versioned owned-core evidence. Legacy fingerprint fields are deliberately not synthesized.
use super::{
    bounded_text, bounded_title, report_safe_path, HOOK_CONTENT_NOTICE, REGISTRATION_TEST_NOTICE,
};
use crate::corpus::{
    records::{DiagnosticHook, Views},
    Exclusion, TestCase,
};
use crate::framework::Formatting;
use crate::normal::digest;
use anyhow::Result;
use serde_json::{json, Value};
use std::borrow::Cow;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Hashes are opaque, run-local equality evidence, never a raw form or baseline identity.
fn key(value: u64) -> String {
    format!("{value:016x}")
}

/// Independent normalization dimensions; unavailable shape/trace evidence stays null.
fn views(value: Option<&Views>, test: bool) -> Value {
    match value {
        None => Value::Null,
        Some(v) => {
            let mut result =
                json!({"body":key(v.body), "shape":v.shape.map(key), "trace":v.trace.map(key)});
            if test {
                result["context"] = json!(key(v.context));
                result["modifiers"] = json!(key(v.modifiers));
            }
            result
        }
    }
}

/// Sanitize and bound every repository-controlled identity before serializing a record.
fn header(kind: &str, path: &Path, line: u32, column: u32) -> (Value, Vec<String>) {
    let mut truncated = Vec::new();
    let path = bounded_text(&report_safe_path(path), "path", &mut truncated);
    (
        json!({"type":kind,"schemaVersion":"0.2","engine":"owned","path":path,"line":line,"column":column}),
        truncated,
    )
}

/// The title has a lossless JSON boundary; ordinary record fields remain plain Unicode.
#[derive(serde::Serialize)]
struct TestRecord {
    #[serde(flatten)]
    fields: Value,
    #[serde(serialize_with = "crate::lang::text::serialize")]
    title: String,
}

/// Render one execution, keeping declaration identity distinct from caller ownership.
fn test(path: &Path, case: &TestCase, trace_allowed: bool) -> TestRecord {
    let (mut record, mut truncated) = header(
        "test",
        case.declaration_path(path),
        case.span.start.line,
        case.span.start.column,
    );
    let title = case
        .name
        .as_ref()
        .map(|name| name.join(" > "))
        .or_else(|| case.full_title.clone())
        .or_else(|| case.title.clone())
        .unwrap_or_default();
    let title = bounded_title(&title, "title", &mut truncated);
    if case.declaration_path(path) != path {
        record["registrationFile"] = json!(bounded_text(
            &report_safe_path(path),
            "registrationFile",
            &mut truncated
        ));
    }
    let compared = case.exclusion.is_none();
    record["row"] = json!(case.row);
    record["runtimeRow"] = json!(case.runtime_row);
    record["iterations"] = json!(case.iterations);
    record["comparable"] = json!(compared);
    record["exclusion"] = json!(case.exclusion.map(|exclusion| match exclusion {
        Exclusion::EmptyBody => "empty-body",
        Exclusion::NoCallback => "no-callback",
        other => other
            .reason()
            .expect("nontrivial exclusion has a reason")
            .0
            .code(),
    }));
    record["unsupported"] = json!(case.unsupported.map(|formatting| {
        let vitest = match formatting {
            Formatting::Vitest3 => "3",
            Formatting::Vitest4 => "4",
            Formatting::Vitest5 => "5",
            Formatting::Unknown => "unknown",
            Formatting::Unmeasured => "unmeasured",
        };
        json!({"feature":"title-rendering","vitest":vitest})
    }));
    record["traceComplete"] = json!(case.trace_complete);
    record["ordinaryEvents"] = json!(case.ordinary_events);
    let trace_compared = compared && trace_allowed;
    let near_eligible = trace_compared
        && case.trace_complete
        && case.ordinary_events >= crate::analysis::MIN_BEHAVIOR_EVENTS_FOR_NEAR_DUPLICATE;
    let subsumption_eligible = trace_compared && case.trace_complete && case.ordinary_events != 0;
    let mut events = case.trace.clone();
    events.sort_unstable();
    record["comparisonKeys"] = json!({
        "duplicate":compared.then(|| key(case.key)),
        "crossFile":compared.then(|| key(case.module_key)),
        "parameterization":trace_compared.then_some(case.parameterization_key).flatten().map(key),
        "similarity":near_eligible.then(|| key(case.similarity_key)),
        "subsumption":subsumption_eligible.then_some(case.subsumption_key).flatten().map(key),
        "name":case.name.as_ref().map(|name| key(digest(&format!("{name:?}")))),
        "rowClass":case.row_class.map(key),
        "eventSet":near_eligible.then(|| key(digest(&format!("{events:?}"))))
    });
    record["views"] = views(case.views.as_deref(), true);
    record["truncatedFields"] = json!(truncated);
    record["contentNotice"] = json!(REGISTRATION_TEST_NOTICE);
    TestRecord {
        fields: record,
        title,
    }
}

/// Render a declaration even when the hook rule has no chain or effect proof for it.
fn hook(path: &Path, hook: &DiagnosticHook) -> Value {
    let (mut record, truncated) =
        header("hook", path, hook.span.start.line, hook.span.start.column);
    record["kind"] = json!(hook.kind);
    record["comparisonKeys"] = json!({"effects":hook.effect_key.map(key)});
    record["views"] = views(hook.views.as_deref(), false);
    record["truncatedFields"] = json!(truncated);
    record["contentNotice"] = json!(HOOK_CONTENT_NOTICE);
    record
}

/// Retain shared text only when it saves enough rendered bytes to pay for the table entry.
struct RepeatedPaths<'a>(HashMap<&'a OsStr, String>);

impl<'a> RepeatedPaths<'a> {
    /// Allow room for the key, value, control byte and spare buckets after table growth.
    const ENTRY_BYTES: usize = 4 * size_of::<(&OsStr, String)>();

    /// Count raw spellings with temporary references before the sort allocates its keys.
    fn new(paths: impl Iterator<Item = &'a Path>) -> Self {
        let mut spellings: Vec<_> = paths.map(Path::as_os_str).collect();
        spellings.sort_unstable();
        let mut repeated = HashMap::new();
        for group in spellings.chunk_by(|left, right| left == right) {
            let spelling = group[0];
            let copies = group.len() - 1;
            let raw_savings = spelling.len().saturating_mul(copies);
            // Only lossy conversion can grow the spelling, by up to three bytes per input byte.
            if raw_savings < Self::ENTRY_BYTES
                && (raw_savings.saturating_mul(3) < Self::ENTRY_BYTES
                    || spelling.to_str().is_some())
            {
                continue;
            }
            let rendered = report_safe_path(Path::new(spelling));
            if rendered.len().saturating_mul(copies) >= Self::ENTRY_BYTES {
                repeated.insert(spelling, rendered);
            }
        }
        Self(repeated)
    }

    /// Borrow a shared sort key or use the original owned key.
    fn key(&self, path: &Path) -> Cow<'_, str> {
        match self.0.get(path.as_os_str()) {
            Some(text) => Cow::Borrowed(text.as_str()),
            None => Cow::Owned(report_safe_path(path)),
        }
    }
}

/// Stable hooks-first emission without copying the owned case/trace populations.
pub(super) fn write(
    files: &[(PathBuf, Vec<TestCase>)],
    hooks: &[(PathBuf, DiagnosticHook)],
    writer: &mut dyn Write,
) -> Result<()> {
    let mut hooks: Vec<_> = hooks.iter().collect();
    if hooks.len() > 1 {
        let paths = RepeatedPaths::new(hooks.iter().copied().map(|(path, _)| path.as_path()));
        hooks.sort_by_cached_key(|(path, hook)| (paths.key(path), hook.span.start));
    }
    for (path, value) in hooks {
        serde_json::to_writer(&mut *writer, &hook(path, value))?;
        writer.write_all(b"\n")?;
    }
    let mut cases: Vec<_> = files
        .iter()
        .flat_map(|(path, cases)| cases.iter().map(move |case| (path, case)))
        .collect();
    if cases.len() > 1 {
        let paths = RepeatedPaths::new(
            cases
                .iter()
                .flat_map(|&(path, case)| [case.declaration_path(path), path.as_path()]),
        );
        cases.sort_by_cached_key(|(path, case)| {
            (
                paths.key(case.declaration_path(path)),
                case.span.start,
                paths.key(path),
                case.gate_row(),
            )
        });
    }
    let trace_skipped = crate::rules::binding_limited_paths(files);
    for (path, case) in cases {
        let trace_allowed = !trace_skipped.contains(path.as_path());
        serde_json::to_writer(&mut *writer, &test(path, case, trace_allowed))?;
        writer.write_all(b"\n")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Short one-test paths remain owned keys while enough repeated rows share one spelling.
    #[test]
    fn diagnostic_sort_keys_share_only_repeated_spellings() {
        let paths = [
            "suite/rows.ts",
            "suite//rows.ts",
            "suite/./rows.ts",
            r"suite\rows.ts",
            "suite/é.ts",
            "suite/\u{200b}rows.ts",
            "suite/\trows.ts",
        ]
        .map(Path::new);
        let aliases = paths[0].to_path_buf();
        let unique = RepeatedPaths::new(paths.into_iter());
        assert!(unique.0.is_empty());
        let once_per_file = RepeatedPaths::new(paths.into_iter().flat_map(|path| [path, path]));
        assert!(once_per_file.0.is_empty());
        let stripped = PathBuf::from("\u{200b}".repeat(RepeatedPaths::ENTRY_BYTES));
        let erased = RepeatedPaths::new([stripped.as_path(); 2].into_iter());
        assert!(erased.0.is_empty());
        let rows = std::iter::repeat_n(aliases.as_path(), RepeatedPaths::ENTRY_BYTES);
        let repeated = RepeatedPaths::new(paths.into_iter().chain(rows));
        assert_eq!(repeated.0.len(), 1);
        for path in paths {
            let key = repeated.key(path);
            assert_eq!(key, report_safe_path(path));
            assert_eq!(
                matches!(key, Cow::Borrowed(_)),
                path.as_os_str() == aliases.as_os_str()
            );
        }
    }

    /// Diagnostic records retain written row indexes and four distinct nested runtime ordinals.
    #[test]
    fn suite_table_records_keep_runtime_rows_separate_from_written_rows() {
        let path = Path::new("rows.test.ts");
        let source = "import {describe,test,expect} from 'vitest';\n\
            describe.each([1,2])('suite %s', n => {\n\
              test.each([3,4])('row %s', v => expect([n,v]).toHaveLength(2));\n\
            });";
        let corpus = crate::corpus::file(
            path,
            source,
            crate::corpus::Setting::vitest5(Path::new(".")),
            &mut crate::corpus::Run::default(),
        )
        .unwrap();
        assert_eq!(corpus.tests.len(), 4);
        assert!(corpus.tests.iter().all(|case| case.exclusion.is_none()));
        let mut output = Vec::new();
        write(&[(path.into(), corpus.tests)], &[], &mut output).unwrap();
        let records = String::from_utf8(output)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(
            records
                .iter()
                .map(|r| r["runtimeRow"].as_u64().unwrap())
                .collect::<Vec<_>>(),
            [0, 1, 2, 3]
        );
        assert_eq!(
            records
                .iter()
                .map(|r| r["row"].as_u64().unwrap())
                .collect::<Vec<_>>(),
            [0, 1, 0, 1]
        );
    }

    /// Binding-limited multi-declaration files withhold trace comparison keys while keeping
    /// exact keys and raw trace views intact, and leaving independent files unaffected.
    #[test]
    fn binding_limited_file_withholds_trace_comparison_keys_in_diagnostics() {
        let limited_path = Path::new("limited.test.ts");
        let clean_path = Path::new("clean.test.ts");
        let source = concat!(
            "import { test, expect } from 'vitest';\n",
            "test('one', () => { expect(1).toBe(1); mark(); });\n",
            "test('two', () => { mark(); expect(1).toBe(1); });\n",
        );
        let mut run = crate::corpus::Run::default();
        let mut limited = crate::corpus::file(
            limited_path,
            source,
            crate::corpus::Setting::vitest5(Path::new(".")),
            &mut run,
        )
        .unwrap()
        .tests;
        let clean = crate::corpus::file(
            clean_path,
            source,
            crate::corpus::Setting::vitest5(Path::new(".")),
            &mut run,
        )
        .unwrap()
        .tests;
        limited[0].views = Some(Box::new(Views {
            body: 1,
            shape: Some(2),
            trace: Some(3),
            context: 4,
            modifiers: 5,
        }));
        limited[1].binding_limited = true;
        limited[1].trace_complete = false;

        let mut output = Vec::new();
        write(
            &[(limited_path.into(), limited), (clean_path.into(), clean)],
            &[],
            &mut output,
        )
        .unwrap();
        let records: Vec<Value> = String::from_utf8(output)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let traced_in_limited = records
            .iter()
            .find(|r| r["path"] == "limited.test.ts" && r["title"] == "one")
            .unwrap();
        assert_eq!(traced_in_limited["traceComplete"], true);
        assert!(traced_in_limited["views"]["trace"].is_string());
        let limited_keys = &traced_in_limited["comparisonKeys"];
        assert!(limited_keys["duplicate"].is_string());
        assert!(limited_keys["crossFile"].is_string());
        for field in ["parameterization", "similarity", "subsumption", "eventSet"] {
            assert!(limited_keys[field].is_null(), "{field} must be null");
        }
        let traced_in_clean = records
            .iter()
            .find(|r| r["path"] == "clean.test.ts" && r["title"] == "one")
            .unwrap();
        let clean_keys = &traced_in_clean["comparisonKeys"];
        for field in ["parameterization", "similarity", "subsumption", "eventSet"] {
            assert!(clean_keys[field].is_string(), "{field} must remain present");
        }
    }
}
