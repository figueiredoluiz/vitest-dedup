//! Per-file CLI settings selected from the existing recorded framework facts.
use vitest_dedup::discovery::SourceFile;
use vitest_dedup::vitest_config::GlobalsDetection;
use vitest_dedup::vitest_projects::{GovernedGlobals, ProjectSet};

/// Select globals without conflating an ungoverned file with an uncertain governed file.
pub(super) fn globals(
    explicit: bool,
    fallback: bool,
    projects: &ProjectSet,
    file: &SourceFile,
) -> (bool, Option<&'static str>) {
    if explicit {
        (true, None)
    } else if let Some(detection) = &file.project_globals {
        // Discovery already pinned down which project admitted this file via its
        // `includeSource` glob (`discovery::SourceFile::project_globals`'s doc comment): an
        // in-source candidate is ordinary application source and never matches any project's
        // `include`, so `projects.globals_for` below would find no governing project and fall
        // back to the repository-wide `globals` answer -- in a `test.projects` monorepo that
        // fallback is often `Unknown`/`Disabled`, silently analyzing a `globals: true`
        // project's in-source tests as if they were not Vitest tests at all. Using the
        // admitting project's own answer directly closes that gap.
        match detection {
            GlobalsDetection::Enabled { .. } => (true, None),
            GlobalsDetection::Disabled { .. } => (false, None),
            // The admitting project's own `globals` could not be read. Unlike the "no
            // governing project" fallback below, this file *was* attributed to a specific
            // project, just not confidently -- silently borrowing the repository-wide answer
            // here would recreate the very silent-omission failure `includeSource` support
            // was supposed to close. Mark the run incomplete instead of guessing.
            _ => (
                false,
                Some(
                    "matched an `includeSource` project whose `globals` could not be \
                     determined; analyzed as `globals: false`, so an in-source test here may \
                     have been missed",
                ),
            ),
        }
    } else {
        // `ProjectSet::globals_for` collapses "no project governs this file" and "a project
        // governs this file, or might, but the answer could not be determined" into the same
        // `GlobalsDetection::Unknown` -- fine for a caller that treats both alike, but the two
        // deserve opposite treatment here. The first is ordinary: nothing project-specific
        // applies, so the repository-wide answer is exactly right. The second is the same
        // silent-omission hazard as the `file.project_globals` arm above -- a project *does*
        // (or might) govern this file, just not confidently -- so it must fail closed instead
        // of quietly borrowing the repository-wide answer. `governed_globals_for` keeps the
        // two distinguishable; `globals_for` cannot.
        match projects.governed_globals_for(&file.path) {
            GovernedGlobals::Enabled => (true, None),
            GovernedGlobals::Disabled => (false, None),
            GovernedGlobals::NotIncluded => (fallback, None),
            // A project governs this file (or might), but its own `globals`, or the
            // `include`/`exclude` that would confirm which project governs, could not be
            // read, and no unanimous-answer shortcut saved it. Sibling of the
            // `file.project_globals` arm above: mark the run incomplete instead of guessing.
            _ => (
                false,
                Some(
                    "matched a `test.projects` entry whose `globals` could not be \
                     determined; analyzed as `globals: false`, so ambient tests here may \
                     have been missed",
                ),
            ),
        }
    }
}
