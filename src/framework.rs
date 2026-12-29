//! The test-framework seam.
//!
//! Everything specific to one test framework is reached through [`Framework`]: the names of its
//! test API, described as data by a [`Dialect`], and its default file globs. Code outside a
//! framework's adapter module reads framework-neutral concepts (suite, test, hook, chain member)
//! and never spells an API name; the boundary test in this module enforces that for the neutral
//! modules. Vitest, in [`vitest`], is the one adapter.

mod lifecycle;
pub mod vitest;
pub use lifecycle::{MockOperation, MockReset};

/// What a registration call registers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Registers {
    /// A test.
    Test,
    /// A suite, whose callback registers more tests, suites and hooks.
    Suite,
    /// A benchmark.
    Bench,
    /// A lifecycle hook.
    Hook(HookTiming),
}

/// A lifecycle hook, by when it runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HookTiming {
    /// Once before the tests of its scope.
    BeforeAll,
    /// Before each test of its scope.
    BeforeEach,
    /// After each test of its scope.
    AfterEach,
    /// Once after the tests of its scope.
    AfterAll,
    /// Around each test of its scope.
    AroundEach,
    /// Around all the tests of its scope.
    AroundAll,
    /// After the current test finishes, registered while it runs.
    OnTestFinished,
    /// After the current test fails, registered while it runs.
    OnTestFailed,
}

/// A name that registers a test, a suite, a benchmark or a hook.
#[derive(Debug)]
pub struct Registration {
    /// The name as written.
    pub name: &'static str,
    /// The alias-free spelling every alias of this registration shares.
    pub canonical: &'static str,
    /// What it registers.
    pub registers: Registers,
}

/// What a member chained onto a registration (`test.skip`, `describe.each(rows)`) means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chain {
    /// Never runs.
    Skip,
    /// Runs while unfocused siblings are skipped.
    Focus,
    /// A placeholder that never runs.
    Todo,
    /// Passes when its body fails.
    ExpectedFailure,
    /// May run alongside its siblings.
    Concurrent,
    /// Runs in order even when its scope is concurrent.
    Sequential,
    /// Runs its children in random order.
    Shuffle,
    /// Skipped when its argument is truthy.
    SkipWhen,
    /// Runs only when its argument is truthy.
    RunWhen,
    /// Registers one copy per table row.
    Table(TableRows),
    /// Builds a new registration function with fixtures.
    FixtureExtension,
    /// Changes fixture values for the scope it is called in.
    FixtureScoping,
}

/// How a framework mock API changes the module context.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mocking {
    /// A mock whose state applies before the module body runs.
    Hoisted,
    /// A mock whose state changes only where the call runs.
    Dynamic,
}

/// One member of a framework's mocking namespace.
#[derive(Debug)]
pub struct MockMember {
    /// The member spelling.
    pub name: &'static str,
    /// How the member changes mock state.
    pub mocking: Mocking,
}

/// How a table row reaches the registered callback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableRows {
    /// An array row is spread into the callback's arguments.
    Spread,
    /// The row is passed whole as the first argument.
    Whole,
}

/// A member that can be chained onto a registration.
#[derive(Debug)]
pub struct ChainMember {
    /// The member name.
    pub name: &'static str,
    /// What it means.
    pub meaning: Chain,
}

/// A name the framework's API exposes besides registrations, such as a utility namespace.
#[derive(Debug)]
pub struct Namespace {
    /// The name as written.
    pub name: &'static str,
    /// The alias-free spelling every alias shares.
    pub canonical: &'static str,
    /// Whether this is an assertion entry exposed by the namespace.
    pub assertion: bool,
}

/// A framework's rendering of literal row-title arguments, with unknown cells retained.
pub type RenderTitle = fn(
    &str,
    &[Option<serde_json::Value>],
    Option<&serde_json::Map<String, serde_json::Value>>,
    usize,
) -> Option<String>;

/// A title input with JSON construction kept separate from non-JSON primitives.
#[derive(Clone, Debug)]
pub enum TitleValue {
    /// A literal JSON construction supplied by the existing title reader.
    Json(serde_json::Value),
    /// A proven primitive, including undefined, bigint and non-finite numbers.
    Scalar(crate::lang::Scalar),
}

/// Which title proof the caller needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TitleMode {
    /// A name safe to compare.
    Comparison,
    /// A possibly truncated report label.
    Display,
    /// A name coupled with exact row-value identity.
    Row,
}

/// Which Vitest formats a file's row titles, as far as its package metadata proves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Formatting {
    /// Vitest 3: as 4, except that a nullish `test.for` item leaves every directive literal, a
    /// directive past the last argument stays literal, `$` is read after `%` substitution, and
    /// `%$` and a positional `$0` are not proved, since 3.0 leaves them literal and 3.1
    /// substitutes them.
    Vitest3,
    /// Vitest 4: `$` values and `%o` pass through `inspect`, so strings are quoted and `0` is `+0`.
    Vitest4,
    /// Vitest 5: `$` values print bare.
    Vitest5,
    /// No metadata names a major: a title is proved only where every measured major agrees.
    Unknown,
    /// A major outside the measured ones: a title with a substitution is not proved.
    Unmeasured,
}

impl Formatting {
    /// The formatting of a Vitest major, or of none.
    pub fn of(major: Option<u64>) -> Self {
        match major {
            Some(3) => Self::Vitest3,
            Some(4) => Self::Vitest4,
            Some(5) => Self::Vitest5,
            Some(_) => Self::Unmeasured,
            None => Self::Unknown,
        }
    }
}

/// Typed row-title rendering, with unknown cells retained independently of undefined.
pub type RenderValues = fn(
    &str,
    &[Option<TitleValue>],
    Option<&std::collections::HashMap<String, TitleValue>>,
    usize,
    TitleMode,
    Formatting,
) -> Option<String>;

/// An assertion entry point: the base the framework's assertions hang off, and the chain members
/// around it whose presence changes what the assertion claims.
#[derive(Debug)]
pub struct AssertionEntry {
    /// The name as written (`expect`).
    pub name: &'static str,
    /// How the behavior trace spells the entry (`expect`, also for `expect.soft`).
    pub label: &'static str,
    /// Members of the base that qualify the entry without changing which assertion runs
    /// (`soft`, `poll`); each is spelled after the label in event text.
    pub qualifiers: &'static [&'static str],
    /// Members between the base and the matcher that alter the assertion's meaning (`not`,
    /// `resolves`, `rejects`). A chain carrying anything else is not an assertion of the
    /// call-matcher form; the property-chain form records its links verbatim instead.
    pub modifiers: &'static [&'static str],
}

/// The kind of framework value a member is read on, for [`Dialect::presence`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holder {
    /// The API module's namespace object.
    Namespace,
    /// A test function (`test`, `it`, `test.skip`, an extended test). A chained one such as
    /// `test.skip` lacks `fn`, which the table still lists.
    Test,
    /// A suite function. As for [`Holder::Test`], `describe.skip` lacks `fn`.
    Suite,
    /// A benchmark function.
    Bench,
    /// The assertion entry point, an arrow function: it has no `prototype`.
    Expect,
    /// A function with none of its own members besides JavaScript's (`test.each`, a hook).
    Leaf,
    /// What a table's call returns (`test.each(rows)`): as [`Holder::Leaf`], but an arrow
    /// function, with no `prototype`.
    Rows,
}

/// Whether a framework value has a member, as measured on the file's major.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presence {
    /// The value has it.
    Present,
    /// The file's major lacks it, or no metadata names a major and no measured major has it: the
    /// member is `undefined`.
    Absent,
    /// The file's major was not measured and no measured major has it, or the holder covers
    /// values that differ on the member.
    Unresolved,
}

/// What each framework value has on one major, as any measured release of it has: own and
/// inherited members, besides JavaScript's own on every function ([`FUNCTION_MEMBERS`]). Each
/// field is a list of parts, so majors can share the names they have in common.
#[derive(Debug)]
pub struct Members {
    /// The major measured.
    pub major: u64,
    /// The API module's exports.
    pub namespace: &'static [&'static [&'static str]],
    /// A test function's.
    pub test: &'static [&'static [&'static str]],
    /// A suite function's.
    pub suite: &'static [&'static [&'static str]],
    /// A benchmark function's.
    pub bench: &'static [&'static [&'static str]],
    /// The assertion entry point's.
    pub expect: &'static [&'static [&'static str]],
}

impl Members {
    /// The parts of what `holder` has.
    fn of(&self, holder: Holder) -> &'static [&'static [&'static str]] {
        match holder {
            Holder::Namespace => self.namespace,
            Holder::Test => self.test,
            Holder::Suite => self.suite,
            Holder::Bench => self.bench,
            Holder::Expect => self.expect,
            Holder::Leaf | Holder::Rows => &[],
        }
    }
}

/// What every function has from JavaScript: its own properties, then `Function.prototype`'s and
/// `Object.prototype`'s. An arrow function has no `prototype`, so [`Dialect::presence`] answers it
/// per holder.
pub const FUNCTION_MEMBERS: [&str; 19] = [
    "name",
    "length",
    "apply",
    "bind",
    "call",
    "toString",
    "constructor",
    "caller",
    "arguments",
    "hasOwnProperty",
    "isPrototypeOf",
    "propertyIsEnumerable",
    "toLocaleString",
    "valueOf",
    "__proto__",
    "__defineGetter__",
    "__defineSetter__",
    "__lookupGetter__",
    "__lookupSetter__",
];

/// One framework's test API, described as data.
#[derive(Debug)]
pub struct Dialect {
    /// Recognizes framework placeholder callbacks without exposing parser nodes.
    pub placeholder: fn(&crate::lang::Tree, crate::lang::NodeId) -> bool,
    /// Renders a row title only when the supplied values establish its runtime text.
    pub render_title: RenderTitle,
    /// Renders a row title for reports: as `render_title`, with long values cut as the
    /// framework's default display limit cuts them, so never a name to compare.
    pub render_display_title: RenderTitle,
    /// Renders primitive row values without encoding special values as JSON sentinels.
    pub render_values: RenderValues,
    /// Pattern and row-shape possibility; false positional input means its first value is opaque.
    pub title_pattern_possible: fn(&str, bool) -> bool,
    /// Modules whose imports are the API.
    pub api_modules: &'static [&'static str],
    /// The `import.meta` member that carries the API in source files, when the framework has one.
    pub in_source_member: Option<&'static str>,
    /// Names that register tests, suites, benchmarks and hooks.
    pub registrations: &'static [Registration],
    /// Other API names: utility namespaces and the assertion entry point.
    pub namespaces: &'static [Namespace],
    /// The canonical namespace whose members control module mocks, if the framework has one.
    pub mocking_namespace: Option<&'static str>,
    /// Members of [`Self::mocking_namespace`] that affect module context.
    pub mocking_members: &'static [MockMember],
    /// The mocking member that loads an actual module without its mock.
    pub actual_module_loader: Option<&'static str>,
    /// The mocking member that stubs a named global binding.
    pub global_stub: Option<&'static str>,
    /// The global binding the framework sets to its API namespace, whatever the globals setting.
    pub api_global: Option<&'static str>,
    /// Members of [`Self::mocking_namespace`] that load no module and replace nothing they are
    /// not handed; some return the namespace ([`Self::chaining_mocking_members`]).
    pub inert_mocking_members: &'static [&'static str],
    /// Intrinsic state operations with separately proved operands and receivers.
    pub mock_lifecycle: &'static [(&'static str, MockOperation)],
    /// Synchronous intrinsic matchers that may observe a proved mock without exposing it.
    pub mock_history_assertions: &'static [&'static str],
    /// Readonly intrinsic path producing a primitive call-count observation.
    pub mock_history_path: &'static [&'static str],
    /// Members of [`Self::inert_mocking_members`] that return the mocking namespace itself (or a
    /// promise of it), so their result is another reference to it.
    pub chaining_mocking_members: &'static [&'static str],
    /// Identifier spellings whose [`Mocking::Hoisted`] member calls the framework hoists; the
    /// same member reached through any other spelling runs where it is written.
    pub hoisting_objects: &'static [&'static str],
    /// Members besides the [`Mocking::Hoisted`] ones that the framework also hoists from a
    /// [`Self::hoisting_objects`] spelling, without affecting module context.
    pub hoisted_helpers: &'static [&'static str],
    /// The assertion entries the behavior trace recognizes.
    pub assertions: &'static [AssertionEntry],
    /// Members that can be chained onto a registration.
    pub chain: &'static [ChainMember],
    /// What each framework value has, per measured major.
    pub members: &'static [Members],
    /// Registrations a test function also carries as members (`test.describe`,
    /// `test.beforeEach`): each is the same function as the top-level export, so calling it
    /// ignores whatever was chained before it.
    pub test_members: &'static [&'static str],
    /// The members a top-level benchmark function has, chainable in any order (`skip`, `todo`).
    pub bench_members: &'static [&'static str],
    /// The benchmark members that take a condition and are called before the registration
    /// (`skipIf(c)`); nothing is chained after one.
    pub bench_conditions: &'static [&'static str],
    /// Keys of a registration's options object that change only how a test is scheduled, never
    /// what it checks (a timeout, retries).
    pub scheduling_options: &'static [&'static str],
    /// The inherited registration option specifying additional body invocations.
    pub repeat_option: &'static str,
    /// Text a matcher's name contains when its assertion records values in a form that prints
    /// constructor and function names (snapshots).
    pub name_observing_matchers: &'static [&'static str],
    /// Name fragments of matchers whose assertions use their source location as a storage key.
    pub source_keyed_matchers: &'static [&'static str],
}

impl Dialect {
    /// Whether a benchmark's callee chain (member names, `()` for a call) uses only members the
    /// benchmark function has. Any other member is undefined, and calling it throws while the file
    /// loads.
    pub fn bench_chain_exists(&self, chain: &[String]) -> bool {
        let mut previous: Option<&str> = None;
        chain.iter().all(|member| {
            let after_members =
                previous.is_none_or(|previous| self.bench_members.contains(&previous));
            let exists = if member == "()" {
                previous.is_some_and(|previous| self.bench_conditions.contains(&previous))
            } else {
                after_members
                    && (self.bench_members.contains(&member.as_str())
                        || self.bench_conditions.contains(&member.as_str()))
            };
            previous = Some(member);
            exists
        })
    }

    /// Whether a value of kind `holder` has the member `name` on the file's `major`. A major no
    /// measurement covers has what some measured major has; any other member is `undefined`
    /// when no metadata names a major, and unresolved on a major outside the measured ones.
    pub fn presence(&self, holder: Holder, name: &str, major: Formatting) -> Presence {
        if holder != Holder::Namespace && FUNCTION_MEMBERS.contains(&name) {
            return Presence::Present;
        }
        // Measured on every release the tables cover: `expect` and a table's runner are arrow
        // functions, and so are some leaves (`onTestFailed`, `describe.skipIf`) but not others
        // (`beforeEach`, `test.skipIf`).
        if name == "prototype" {
            match holder {
                Holder::Test | Holder::Suite | Holder::Bench => return Presence::Present,
                Holder::Leaf => return Presence::Unresolved,
                Holder::Namespace | Holder::Expect | Holder::Rows => {}
            }
        }
        let has = |members: &&Members| members.of(holder).iter().any(|part| part.contains(&name));
        let measured = match major {
            Formatting::Vitest3 => Some(3),
            Formatting::Vitest4 => Some(4),
            Formatting::Vitest5 => Some(5),
            Formatting::Unknown | Formatting::Unmeasured => None,
        }
        .and_then(|major| self.members.iter().find(|members| members.major == major));
        match measured {
            Some(members) if has(&members) => Presence::Present,
            Some(_) => Presence::Absent,
            None if self.members.iter().any(|members| has(&members)) => Presence::Present,
            None if major == Formatting::Unmeasured => Presence::Unresolved,
            None => Presence::Absent,
        }
    }

    /// Whether the API module exports this name in every measured major's namespace table.
    pub(crate) fn has_common_namespace_export(&self, name: &str) -> bool {
        !self.members.is_empty()
            && self
                .members
                .iter()
                .all(|members| members.namespace.iter().any(|names| names.contains(&name)))
    }

    /// The registration `name` stands for, if any.
    pub fn registration(&self, name: &str) -> Option<&'static Registration> {
        let registrations: &'static [Registration] = self.registrations;
        registrations
            .iter()
            .find(|registration| registration.name == name)
    }

    /// The hook `name` registers, if it registers one.
    pub fn hook(&self, name: &str) -> Option<HookTiming> {
        match self.registration(name)?.registers {
            Registers::Hook(hook) => Some(hook),
            _ => None,
        }
    }

    /// What chaining `name` means, if it is a chain member.
    pub fn chain_member(&self, name: &str) -> Option<Chain> {
        self.chain
            .iter()
            .find(|member| member.name == name)
            .map(|member| member.meaning)
    }

    /// What the member `name` of a test function registers, if it is one of
    /// [`Self::test_members`].
    pub fn test_member(&self, name: &str) -> Option<Registers> {
        self.test_members
            .contains(&name)
            .then(|| self.registration(name))
            .flatten()
            .map(|registration| registration.registers)
    }

    /// The canonical spelling of the non-registration API name `name`, if it is one.
    pub fn namespace(&self, name: &str) -> Option<&'static str> {
        self.namespaces
            .iter()
            .find(|namespace| namespace.name == name)
            .map(|namespace| namespace.canonical)
    }

    /// Whether the framework exposes this name as an assertion.
    pub fn is_assertion_namespace(&self, name: &str) -> bool {
        self.namespaces
            .iter()
            .any(|namespace| namespace.name == name && namespace.assertion)
    }

    /// What a member of the mocking namespace does.
    pub fn mocking_member(&self, name: &str) -> Option<Mocking> {
        self.mocking_members
            .iter()
            .find(|member| member.name == name)
            .map(|member| member.mocking)
    }

    /// Whether a hoisted mock member called on the identifier spelled `object` is hoisted.
    pub fn hoists(&self, object: &str) -> bool {
        self.hoisting_objects.contains(&object)
    }

    /// Whether the framework hoists the member named `name` when it is spelled on a hoisting
    /// object.
    pub fn hoisted_member(&self, name: &str) -> bool {
        self.mocking_member(name) == Some(Mocking::Hoisted) || self.hoisted_helpers.contains(&name)
    }

    /// The assertion entry the name `name` spells, if it is one.
    pub fn assertion(&self, name: &str) -> Option<&'static AssertionEntry> {
        self.assertions.iter().find(|entry| entry.name == name)
    }

    /// Whether `module` is one of the modules the API is imported from.
    pub fn is_api_module(&self, module: &str) -> bool {
        self.api_modules.contains(&module)
    }

    /// Declared API spellings for framework-neutral boundary checks.
    /// Assertion metadata and mock-history paths do not contribute names.
    pub fn names(&self) -> impl Iterator<Item = &'static str> {
        let registrations: &'static [Registration] = self.registrations;
        let namespaces: &'static [Namespace] = self.namespaces;
        let chain: &'static [ChainMember] = self.chain;
        self.api_modules
            .iter()
            .copied()
            .chain(self.in_source_member)
            .chain(registrations.iter().map(|registration| registration.name))
            .chain(namespaces.iter().map(|namespace| namespace.name))
            .chain(self.mocking_members.iter().map(|member| member.name))
            .chain(self.actual_module_loader)
            .chain(self.global_stub)
            .chain(self.inert_mocking_members.iter().copied())
            .chain(self.chaining_mocking_members.iter().copied())
            .chain(self.mock_lifecycle.iter().map(|(name, _)| *name))
            .chain(self.api_global)
            .chain(self.hoisting_objects.iter().copied())
            .chain(self.hoisted_helpers.iter().copied())
            .chain(chain.iter().map(|member| member.name))
            .chain(self.test_members.iter().copied())
            .chain(self.scheduling_options.iter().copied())
            .chain(std::iter::once(self.repeat_option))
            .chain(self.name_observing_matchers.iter().copied())
            .chain(self.source_keyed_matchers.iter().copied())
    }
}

/// The file globs a framework selects test files with when its configuration does not say.
#[derive(Debug)]
pub struct FileDefaults {
    /// Test files.
    pub include: &'static [&'static str],
    /// Type-test files, consulted only when type checking is enabled.
    pub typecheck_include: &'static [&'static str],
    /// Benchmark files.
    pub benchmark_include: &'static [&'static str],
    /// Paths excluded from benchmark files.
    pub benchmark_exclude: &'static [&'static str],
    /// Paths excluded from test files.
    pub exclude: &'static [&'static str],
}

/// A test framework, as the analyzer needs to know it.
pub trait Framework: Sync {
    /// Its test API.
    fn dialect(&self) -> &'static Dialect;
    /// Its default file globs.
    fn file_defaults(&self) -> &'static FileDefaults;
}

/// The framework the analyzer reads.
pub fn current() -> &'static dyn Framework {
    &vitest::Vitest
}

#[cfg(test)]
mod tests;

impl crate::memory::HeapBytes for HookTiming {
    /// Every lifecycle phase is an inline tag.
    fn heap_bytes(&self) -> usize {
        match self {
            Self::BeforeAll
            | Self::BeforeEach
            | Self::AfterEach
            | Self::AfterAll
            | Self::AroundEach
            | Self::AroundAll
            | Self::OnTestFinished
            | Self::OnTestFailed => 0,
        }
    }
}

impl crate::memory::HeapBytes for Registers {
    /// Registration tags own no heap, including the inline lifecycle phase.
    fn heap_bytes(&self) -> usize {
        match self {
            Self::Test | Self::Suite | Self::Bench => 0,
            Self::Hook(timing) => timing.heap_bytes(),
        }
    }
}
