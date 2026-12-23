//! Report explanations for existing extraction exclusions.

use crate::model::ExclusionReason;

/// Why a test is left out of comparison.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Exclusion {
    /// It is registered inside a function that is neither a suite body nor an iteration callback,
    /// so what registers it, and how often, depends on a caller.
    RegisteredInsideFunction,
    /// Its callback has an empty body.
    EmptyBody,
    /// It has no callback: nothing after the title but options or literals, which Vitest marks
    /// `todo`.
    NoCallback,
    /// A spread argument, or a callee the analysis cannot read, may hide the callback that runs.
    UnreadableCallback,
    /// A tagged row's cells or callback bindings have no complete primitive proof.
    UnprovedTableRow,
    /// The next table invocation would exceed this root file's expanded case allowance.
    TableCaseLimit,
    /// It reads state another test writes, a hook accumulates, or a hook sets outside its own
    /// lifecycle.
    OrderDependentState,
    /// Its body is deeper than the normal form reads, so it can match nothing.
    TruncatedBody,
    /// Its callback is passed by name, not written inline: whether that binding is reassigned, or
    /// shared with another test, decides what runs.
    NamedCallback,
    /// It is a benchmark, which is not compared yet.
    Benchmark,
    /// A wrapper call, a module load or a registration function read as a value registers it: the
    /// file does not spell the tests, nor how many there are, so one is counted per site.
    RegisteredElsewhere,
    /// A runner's effects on its calling scope have no complete invocation proof.
    UnprovedRunner,
    /// Direct eval can observe or change bindings outside the static reference graph.
    DynamicBindings,
    /// A module the file imports could not be parsed, so what it exports, and registers, is
    /// unknown.
    UnreadableImport,
    /// The file's imports and re-exports reach distinct helpers that register on load, at least
    /// one of them only through a re-export that records no load; how many tests they register
    /// together is not read, so the registrations the analyzer could not establish as loaded are
    /// not counted. A load it established stays counted.
    MultipleConditionalLoads,
    /// The file reaches more conditional registration helpers than the provider tracker retains.
    ConditionalProviderLimit,
    /// Import analysis stopped at a depth or aggregate work bound.
    ImportLimit,
    /// A package manifest the file's imports need could not be read, so what they import is
    /// unknown.
    UnreadableManifest,
    /// A Vitest mock runs where it is written, or a hoisted one is nested where Vitest refuses
    /// the file.
    NonHoistedMock,
    /// A hoisted mock factory is not written as an inline function.
    UnreadableMockFactory,
    /// A fixture value requires evaluating user code the analyzer does not model.
    UnreadableFixture,
    /// The declaration title cannot be proved, so neither its name nor invocation is comparable.
    UnresolvedTitle,
    /// An enclosing suite's row inputs or bounded population could not be proved.
    UnprovedSuiteRow,
    /// A registration option may set the number of body invocations to an unknown value.
    UnprovedRepeatCount,
    /// An enclosing loop or iteration callback registers it a number of times not proved.
    UnprovedLoopPopulation,
}

impl Exclusion {
    /// The report's reason code and sentence, for an exclusion that leaves a test unresolved;
    /// `None` for a test with nothing to compare.
    pub fn reason(self) -> Option<(ExclusionReason, &'static str)> {
        if let Some(detail) = self.unresolved_context() {
            return Some((ExclusionReason::UnresolvedContext, detail));
        }
        if let Some(detail) = self.unreadable_helper() {
            return Some((ExclusionReason::HelperExportUnreadable, detail));
        }
        self.specific_reason()
    }

    fn unresolved_context(self) -> Option<&'static str> {
        Some(match self {
            Self::UnprovedRepeatCount => "the effective number of test body invocations could not be proved",
            Self::UnprovedLoopPopulation => "how many times an enclosing loop registers this test could not be proved",
            Self::UnprovedTableRow => "the tagged table row's inputs or callback bindings could not be proved",
            Self::TableCaseLimit => "the file's table expansion allowance was exhausted; the skipped test or suite rows have unverified inputs",
            Self::UnprovedSuiteRow => "the enclosing suite table's inputs or bounded invocation population could not be proved",
            Self::TruncatedBody => "a test's body is deeper than the analyzer reads, so it cannot be compared",
            Self::DynamicBindings => "direct eval can observe or change lexical bindings outside static analysis",
            Self::NonHoistedMock => "a Vitest mock runs where it is written, or is nested where Vitest refuses the file, so no \
                 file-wide mock state applies",
            Self::UnresolvedTitle => "the test title could not be resolved, so the declaration cannot be compared",
            _ => return None,
        })
    }

    fn unreadable_helper(self) -> Option<&'static str> {
        Some(match self {
            Self::UnreadableImport => {
                "a helper module the file imports could not be parsed, so what it exports and \
                 registers is unknown"
            }
            Self::ImportLimit => {
                "import analysis reached its depth or aggregate work limit, so imported effects \
                 and registrations are unknown"
            }
            Self::MultipleConditionalLoads => {
                "a file reaches more than one conditional registration helper and at least one of \
                 them only through a re-export that records no load, so the registrations the \
                 analyzer could not establish are not counted"
            }
            Self::ConditionalProviderLimit => {
                "conditional registration helper tracking exceeded its limit, so the number of \
                 registrations that could not be established is unknown"
            }
            _ => return None,
        })
    }

    /// Reasons with an individual report code. Shared codes are handled by their own match.
    fn specific_reason(self) -> Option<(ExclusionReason, &'static str)> {
        Some(match self {
            Self::RegisteredInsideFunction => (
                ExclusionReason::RegisteredInsideFunction,
                "a test is registered inside a function whose caller decides what it registers",
            ),
            Self::OrderDependentState => (
                ExclusionReason::OrderDependentState,
                "a test reads state another test writes, a hook accumulates, or a hook outside \
                 its own before-hooks sets, so it depends on which tests ran first",
            ),
            Self::Benchmark => (
                ExclusionReason::UnsupportedBenchmark,
                "a benchmark is counted but not compared yet",
            ),
            Self::RegisteredElsewhere => (
                ExclusionReason::RegisteredElsewhere,
                "a wrapper call, a module load or a registration function read as a value \
                 registers tests this file does not spell",
            ),
            Self::UnprovedRunner => (
                ExclusionReason::HelperEffectsUnproved,
                "a runner's invocation is unproved; its calling scope is excluded",
            ),
            Self::UnreadableCallback
            | Self::NamedCallback
            | Self::UnreadableManifest
            | Self::UnreadableMockFactory
            | Self::UnreadableFixture => return self.unreadable_input(),
            Self::UnprovedRepeatCount
            | Self::UnprovedLoopPopulation
            | Self::UnprovedTableRow
            | Self::TableCaseLimit
            | Self::UnprovedSuiteRow
            | Self::TruncatedBody
            | Self::DynamicBindings
            | Self::NonHoistedMock
            | Self::UnresolvedTitle
            | Self::UnreadableImport
            | Self::ImportLimit
            | Self::MultipleConditionalLoads
            | Self::ConditionalProviderLimit
            | Self::EmptyBody
            | Self::NoCallback => return None,
        })
    }

    fn unreadable_input(self) -> Option<(ExclusionReason, &'static str)> {
        Some(match self {
            Self::UnreadableCallback => (
                ExclusionReason::UnreadableCallback,
                "a test's callback is hidden behind a spread argument or an unreadable callee",
            ),
            Self::NamedCallback => (
                ExclusionReason::NamedCallback,
                "a test's callback is passed by name, and the analyzer reads only inline callbacks",
            ),
            Self::UnreadableManifest => (
                ExclusionReason::PackageManifestUnreadable,
                "a package manifest the file's imports need could not be read as a UTF-8 regular \
                 file of at most 1 MiB, so what they import is unknown",
            ),
            Self::UnreadableMockFactory => (
                ExclusionReason::MockFactoryUnreadable,
                "a `vi.mock` factory could not be read, so the tests it governs were excluded",
            ),
            Self::UnreadableFixture => (
                ExclusionReason::FixtureUnreadable,
                "a `test.extend` fixture value could not be read, so the tests it governs were excluded",
            ),
            _ => return None,
        })
    }

    /// Whether a test excluded for this reason keeps its name: only its callback is refused, and
    /// a name is read from the registration alone.
    pub fn keeps_name(self) -> bool {
        matches!(self, Self::EmptyBody | Self::NoCallback)
    }
}
