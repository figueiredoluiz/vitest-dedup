//! The Vitest adapter: its test API as a [`Dialect`], its default file globs, and the reading of
//! its configuration files ([`config`], [`projects`]).
//!
//! The names here are the ones `docs/vitest-surface.md` documents.

use super::{
    AssertionEntry, Chain, ChainMember, Dialect, FileDefaults, Framework, HookTiming, MockMember,
    Mocking, Namespace, Registers, Registration, TableRows,
};

use members::{V3, V4, V5};

pub use default_globs::{
    DEFAULT_BENCHMARK_EXCLUDE_GLOBS, DEFAULT_BENCHMARK_INCLUDE_GLOBS, DEFAULT_EXCLUDE_GLOBS,
    DEFAULT_INCLUDE_GLOBS, DEFAULT_TYPECHECK_INCLUDE_GLOBS, FILE_DEFAULTS,
};

pub mod config;
mod default_globs;
mod members;
pub mod projects;
mod stub;
mod titles;
pub mod version;

/// Vitest.
#[derive(Debug)]
pub struct Vitest;

impl Framework for Vitest {
    fn dialect(&self) -> &'static Dialect {
        &DIALECT
    }

    fn file_defaults(&self) -> &'static FileDefaults {
        &FILE_DEFAULTS
    }
}

// Table entries are built by macros rather than `const fn`s: a `const fn` called only in a static
// runs at compile time, so coverage would report its body as never executed.

/// A registration entry.
macro_rules! registration {
    ($name:literal, $canonical:literal, $registers:expr) => {
        Registration {
            name: $name,
            canonical: $canonical,
            registers: $registers,
        }
    };
}

/// A hook registration, whose canonical spelling is its own name.
macro_rules! hook {
    ($name:literal, $hook:expr) => {
        registration!($name, $name, Registers::Hook($hook))
    };
}

/// A chain member entry.
macro_rules! member {
    ($name:literal, $meaning:expr) => {
        ChainMember {
            name: $name,
            meaning: $meaning,
        }
    };
}

/// Vitest's test API (`docs/vitest-surface.md` sections 1, 2, 4, 5, 6, 7, 8 and 12).
pub static DIALECT: Dialect = Dialect {
    placeholder: stub::callback,
    render_title: titles::render,
    render_values: titles::render_values,
    title_pattern_possible: titles::pattern_possible,
    render_display_title: titles::render_display,
    api_modules: &["vitest"],
    in_source_member: Some("vitest"),
    registrations: &[
        registration!("test", "test", Registers::Test),
        registration!("it", "test", Registers::Test),
        registration!("describe", "describe", Registers::Suite),
        registration!("suite", "describe", Registers::Suite),
        registration!("bench", "bench", Registers::Bench),
        hook!("beforeAll", HookTiming::BeforeAll),
        hook!("beforeEach", HookTiming::BeforeEach),
        hook!("afterEach", HookTiming::AfterEach),
        hook!("afterAll", HookTiming::AfterAll),
        hook!("aroundEach", HookTiming::AroundEach),
        hook!("aroundAll", HookTiming::AroundAll),
        hook!("onTestFinished", HookTiming::OnTestFinished),
        hook!("onTestFailed", HookTiming::OnTestFailed),
    ],
    namespaces: &[
        Namespace {
            name: "vi",
            canonical: "vi",
            assertion: false,
        },
        Namespace {
            name: "vitest",
            canonical: "vi",
            assertion: false,
        },
        Namespace {
            name: "expect",
            canonical: "expect",
            assertion: true,
        },
        Namespace {
            name: "expectTypeOf",
            canonical: "expectTypeOf",
            assertion: true,
        },
        Namespace {
            name: "assertType",
            canonical: "assertType",
            assertion: true,
        },
    ],
    mocking_namespace: Some("vi"),
    mocking_members: &[
        MockMember {
            name: "mock",
            mocking: Mocking::Hoisted,
        },
        MockMember {
            name: "unmock",
            mocking: Mocking::Hoisted,
        },
        MockMember {
            name: "doMock",
            mocking: Mocking::Dynamic,
        },
        MockMember {
            name: "doUnmock",
            mocking: Mocking::Dynamic,
        },
    ],
    actual_module_loader: Some("importActual"),
    global_stub: Some("stubGlobal"),
    api_global: Some("__vitest_index__"),
    mock_history_path: &["mock", "calls", "length"],
    mock_history_assertions: &[
        "toHaveBeenCalled",
        "toHaveBeenCalledTimes",
        "toHaveBeenCalledWith",
        "toHaveBeenLastCalledWith",
        "toHaveBeenNthCalledWith",
        "toHaveReturned",
        "toHaveReturnedTimes",
        "toHaveReturnedWith",
    ],
    mock_lifecycle: &[
        ("fn", super::MockOperation::Factory),
        (
            "clearAllMocks",
            super::MockOperation::GlobalReset(super::MockReset::Clear),
        ),
        (
            "resetAllMocks",
            super::MockOperation::GlobalReset(super::MockReset::Reset),
        ),
        (
            "restoreAllMocks",
            super::MockOperation::GlobalReset(super::MockReset::Restore),
        ),
        (
            "mockClear",
            super::MockOperation::InstanceReset(super::MockReset::Clear),
        ),
        (
            "mockReset",
            super::MockOperation::InstanceReset(super::MockReset::Reset),
        ),
        (
            "mockRestore",
            super::MockOperation::InstanceReset(super::MockReset::Restore),
        ),
    ],
    inert_mocking_members: &[
        "fn",
        "spyOn",
        "mocked",
        "isMockFunction",
        "clearAllMocks",
        "resetAllMocks",
        "restoreAllMocks",
        "useFakeTimers",
        "useRealTimers",
        "isFakeTimers",
        "advanceTimersByTime",
        "advanceTimersByTimeAsync",
        "advanceTimersToNextTimer",
        "advanceTimersToNextTimerAsync",
        "advanceTimersToNextFrame",
        "runAllTimers",
        "runAllTimersAsync",
        "runOnlyPendingTimers",
        "runOnlyPendingTimersAsync",
        "runAllTicks",
        "clearAllTimers",
        "getTimerCount",
        "setSystemTime",
        "getMockedSystemTime",
        "getRealSystemTime",
        "stubEnv",
        "unstubAllEnvs",
        "unstubAllGlobals",
        "waitFor",
        "waitUntil",
        "hoisted",
        "resetModules",
        "dynamicImportSettled",
    ],
    chaining_mocking_members: &[
        "clearAllMocks",
        "resetAllMocks",
        "restoreAllMocks",
        "useFakeTimers",
        "useRealTimers",
        "advanceTimersByTime",
        "advanceTimersByTimeAsync",
        "advanceTimersToNextTimer",
        "advanceTimersToNextTimerAsync",
        "advanceTimersToNextFrame",
        "runAllTimers",
        "runAllTimersAsync",
        "runOnlyPendingTimers",
        "runOnlyPendingTimersAsync",
        "runAllTicks",
        "clearAllTimers",
        "setSystemTime",
        "stubEnv",
        "unstubAllEnvs",
        "unstubAllGlobals",
        "resetModules",
    ],
    hoisting_objects: &["vi", "vitest"],
    hoisted_helpers: &["hoisted"],
    assertions: &[AssertionEntry {
        name: "expect",
        label: "expect",
        qualifiers: &["soft", "poll"],
        modifiers: &["not", "resolves", "rejects"],
    }],
    chain: &[
        member!("skip", Chain::Skip),
        member!("only", Chain::Focus),
        member!("todo", Chain::Todo),
        member!("fails", Chain::ExpectedFailure),
        member!("concurrent", Chain::Concurrent),
        // [v5 CHANGE] removed in v5, but pre-v5 code still contains it.
        member!("sequential", Chain::Sequential),
        member!("shuffle", Chain::Shuffle),
        member!("skipIf", Chain::SkipWhen),
        member!("runIf", Chain::RunWhen),
        member!("each", Chain::Table(TableRows::Spread)),
        member!("for", Chain::Table(TableRows::Whole)),
        member!("extend", Chain::FixtureExtension),
        member!("override", Chain::FixtureScoping),
        member!("scoped", Chain::FixtureScoping),
    ],
    members: &[V3, V4, V5],
    // What Vitest 4.1.12's top-level `bench` has, measured: no `each`, `for` or `concurrent`.
    bench_members: &["skip", "only", "todo"],
    bench_conditions: &["skipIf", "runIf"],
    // `createTaskCollector` assigns these to every test function, extended ones included.
    test_members: &[
        "describe",
        "suite",
        "beforeEach",
        "afterEach",
        "beforeAll",
        "afterAll",
        "aroundEach",
        "aroundAll",
    ],
    scheduling_options: &["timeout", "retry"],
    repeat_option: "repeats",
    name_observing_matchers: &["Snapshot"],
    source_keyed_matchers: &["InlineSnapshot"],
};
