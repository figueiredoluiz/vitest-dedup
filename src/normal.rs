//! Normal forms: a syntax tree turned into text that is equal exactly when two pieces of code are
//! claimed to behave alike.
//!
//! Each normalization merges spellings that run identically (`docs` of the rule it serves record
//! the runtime justification) and keeps apart those that do not. An identifier declared outside the
//! node being normalized is named by its declaration, never evaluated: see [`Normalizer::external`].
//! A test's key and its context are assembled from the pieces here.

mod completion;
mod form;
mod hooks;
pub(crate) use form::{MAX_CLASS_RENDER_BYTES, UNSCOPED_PRIVATE};
mod identity;
mod population;
#[cfg(test)]
pub(crate) use population::JUMP_SCANS;
pub(crate) mod row_identity;
mod row_values;
mod rows;
mod suites;
pub(crate) mod titles;

pub(crate) use hooks::primitive;
pub use population::Population;
pub use rows::{Expected, Modifiers, RepeatCount, Row, TableRow};
pub use suites::Activation;

use crate::framework::{Dialect, HookTiming};
use crate::inventory::Inventory;
use crate::lang::{Declaration, Name, NodeId, Parsed, Scopes, Span, SymbolId, Tree};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

/// A 64-bit digest of `text`, for keys compared within one run.
pub fn digest(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

/// Identities of what project modules export, shared by every file of one run.
#[derive(Debug, Default)]
pub struct Exports {
    sources: crate::lang::Sources,
    /// Primitive export proofs share the same source authority as declaration identities.
    values: RefCell<crate::memory::RetainedMap<(PathBuf, String), Option<crate::lang::Scalar>>>,
    known: RefCell<crate::memory::RetainedMap<(PathBuf, String), Option<String>>>,
}

impl Exports {
    /// One private identity cache belongs to one source authority for its whole lifetime.
    pub(crate) fn with_sources(sources: crate::lang::Sources) -> Self {
        Self {
            sources,
            ..Self::default()
        }
    }
}

/// What a normalization reads besides the module.
#[derive(Clone, Copy, Debug)]
pub struct Setting<'a> {
    /// The framework's API.
    pub dialect: &'a Dialect,
    /// The analysis root: imports resolving outside it are named by their spelling.
    pub root: &'a Path,
    /// Export identities shared across the run.
    pub exports: &'a Exports,
    /// How the file's Vitest formats row titles.
    pub formatting: crate::framework::Formatting,
}

/// A hook's callback, with when it runs and where it applies.
#[derive(Clone, Copy, Debug)]
pub struct HookBody {
    /// The callback.
    pub callback: NodeId,
    /// The callback's span.
    pub span: Span,
    /// When it runs.
    pub timing: HookTiming,
    /// The suite callback it is registered in, `None` at module level.
    pub scope: Option<Span>,
    /// Whether it is registered whenever its file or suite runs: a statement directly in the
    /// program or the suite's body, not under a condition or inside another function.
    pub unconditional: bool,
    /// Where its registration runs, for an inline callback and one passed by name alike.
    pub registered: Registration,
}

/// Where a hook's registration runs, which decides the tests it runs around.
#[derive(Clone, Copy, Debug)]
pub struct Registration {
    /// The nearest function around the registering call (a suite's callback, or a helper that
    /// registers for whoever calls it), `None` at module level. A test registered inside it gets
    /// the hook wherever that function's registrations land.
    pub function: Option<Span>,
    /// Whether that function is a suite's callback (or there is none), so where the hook lands
    /// among the file's suites is known.
    pub in_suite: bool,
    /// Whether it registers whenever that function runs: a statement directly in its body, not
    /// under a condition.
    pub unconditional: bool,
}

/// What registration-time structure the normal form of a module depends on.
#[derive(Clone, Debug, Default)]
pub struct Structure {
    /// Framework setup utilities could replace imported module values.
    pub setup_access: bool,
    /// The inventory cannot license readonly substitutions in the presence of direct eval.
    pub direct_eval: bool,
    /// Suite callbacks, by the registering call that receives each.
    pub suites: HashMap<NodeId, NodeId>,
    /// Callbacks that run under the context: test, bench and hook bodies.
    pub run_time: Vec<Span>,
    /// Test and bench bodies.
    pub tests: Vec<Span>,
    /// Hook bodies.
    pub hooks: Vec<HookBody>,
    /// Nodes whose value is a registration function.
    pub registration_values: HashSet<NodeId>,
}

impl Structure {
    /// The structure an inventory found: which callbacks are suite bodies and which run later. A
    /// callback passed by name is the local function it names.
    pub fn of(parsed: &Parsed, inventory: &Inventory) -> Self {
        let tree = &parsed.tree;
        use crate::framework::Registers;
        use crate::inventory::SiteKind;
        let mut structure = Structure {
            setup_access: inventory.setup_access,
            direct_eval: inventory.direct_eval,
            registration_values: inventory.registration_values.clone(),
            ..Structure::default()
        };
        let suite_calls: HashSet<NodeId> = inventory
            .sites
            .iter()
            .filter(|site| site.kind == SiteKind::Registers(Registers::Suite))
            .map(|site| site.node)
            .collect();
        for site in &inventory.sites {
            if matches!(site.kind, SiteKind::Wrapper(_)) {
                continue;
            }
            let titled = !matches!(site.kind, SiteKind::Registers(Registers::Hook(_)));
            let inline = callback(tree, &parsed.scopes, site.node, titled)
                .filter(|callback| callback.inline)
                .and_then(|callback| callback.function);
            // A function passed by name may be any argument (a timeout can be a binding too): each
            // local function an argument names counts as code that runs at test time, so what it
            // writes is seen. It is never a suite body, and a named hook never a reset.
            let named = || {
                tree.list(site.node, "arguments")
                    .into_iter()
                    .flatten()
                    .skip(usize::from(titled))
                    .filter_map(|argument| local_function(tree, &parsed.scopes, argument))
                    .collect::<Vec<_>>()
            };
            // The nearest function around the registration: a suite's callback, or another
            // function, which registers it only for whoever calls it.
            let registration = || {
                let around = tree
                    .ancestors(site.node)
                    .find(|&ancestor| tree.is_function(ancestor));
                let suite = around.filter(|&function| {
                    tree.outer_parent(function)
                        .is_some_and(|call| suite_calls.contains(&call))
                });
                // Registered whenever the file or its suite runs: a statement directly in the
                // program or in the suite's own body, not under a condition or loop.
                let body = match around {
                    Some(function) => tree.child(function, "body"),
                    None => Some(tree.root()),
                };
                let direct = tree
                    .outer_parent(site.node)
                    .filter(|statement| tree.kind(*statement) == "ExpressionStatement")
                    .and_then(|statement| tree.parent(statement))
                    == body;
                let in_suite = around.is_none() || suite.is_some();
                (
                    suite.map(|suite| tree.span(suite)),
                    in_suite && direct,
                    Registration {
                        function: around.map(|function| tree.span(function)),
                        in_suite,
                        unconditional: direct,
                    },
                )
            };
            let Some(callback) = inline else {
                // A named suite body runs while the file registers, so it stays registration time.
                if site.kind == SiteKind::Registers(Registers::Suite) {
                    continue;
                }
                for function in named() {
                    structure.run_time.push(tree.span(function));
                    match site.kind {
                        SiteKind::Registers(Registers::Hook(timing)) => {
                            structure.hooks.push(HookBody {
                                callback: function,
                                span: tree.span(function),
                                timing,
                                scope: None,
                                unconditional: false,
                                registered: registration().2,
                            })
                        }
                        _ => structure.tests.push(tree.span(function)),
                    }
                }
                continue;
            };
            match site.kind {
                SiteKind::Registers(Registers::Suite) => {
                    structure.suites.insert(callback, site.node);
                }
                SiteKind::Registers(Registers::Hook(timing)) => {
                    structure.run_time.push(tree.span(callback));
                    let (scope, unconditional, registered) = registration();
                    structure.hooks.push(HookBody {
                        callback,
                        span: tree.span(callback),
                        timing,
                        scope,
                        unconditional,
                        registered,
                    });
                }
                SiteKind::Registers(_) => {
                    structure.run_time.push(tree.span(callback));
                    structure.tests.push(tree.span(callback));
                }
                SiteKind::Wrapper(_) => {}
            }
        }
        structure
    }

    /// Whether `span` lies in a callback that runs under the context.
    pub fn at_run_time(&self, span: Span) -> bool {
        self.run_time.iter().any(|body| body.contains(span))
    }
}

/// State of one normalization.
pub struct Walk {
    /// The span of the node being written: what separates its own declarations, numbered by
    /// appearance, from outside bindings named by what declares them.
    pub(crate) root: Span,
    /// The root's own declarations, numbered in order of appearance.
    locals: HashMap<SymbolId, usize>,
    /// Whether the root reads a function's or class's name, which renaming would change.
    names_observed: bool,
    /// Private names each enclosing class body declares, innermost last.
    privates: Vec<Vec<String>>,
    /// Bindings replaced by the normal form of what they are bound to (a table row's cells; the
    /// trace's member-access substitutions).
    pub(crate) substitutions: HashMap<SymbolId, String>,
    /// Outside bindings that each hold one object, numbered in order of appearance. The trace's
    /// policy turns the numbering off: its events render one at a time, and an ordinal taken at
    /// first render would make two tests whose setups run in opposite orders key apart.
    objects: HashMap<SymbolId, usize>,
    /// Whether the root's parameters are all bound, so it reads as a callback that takes none.
    bound_parameters: bool,
    /// How many type-level nodes enclose the current one.
    in_type: usize,
    /// The trace's naming policy: an outside binding that holds one object is named by its
    /// declaration alone, without this walk's ordinal.
    pub(crate) trace: bool,
    /// Literals render by kind for body shapes and assertion-subject shapes.
    pub(crate) structural: bool,
    /// Text appended to a symbol's rendering wherever it appears (a destructured binding's
    /// property path, a retained binding's source). A suffix can only tell two events apart,
    /// never make them equal.
    pub(crate) suffixes: HashMap<SymbolId, String>,
    /// Locals whose one read stands for their own initializer (the trace's single-use inlining):
    /// the read renders the initializer's form, at the position the read occupies, with the
    /// numbering the walk has reached by then.
    pub(crate) inline: HashMap<SymbolId, NodeId>,
    /// Local classes the trace renders by their content wherever a read names them, so two
    /// constructions over different classes never share a shape.
    pub(crate) classes: HashMap<SymbolId, NodeId>,
    /// Bytes class rendering has written, counted at every level of a nested expansion.
    pub(crate) class_bytes: usize,
    /// A class read went unexpanded because [`form::MAX_CLASS_RENDER_BYTES`] was spent.
    pub(crate) class_budget_spent: bool,
}

impl Walk {
    /// A walk over `root`: its own declarations numbered by appearance, outside bindings named by
    /// what declares them. `trace` selects the trace's two naming policies; the other policy
    /// fields start off.
    fn new(
        root: Span,
        names_observed: bool,
        substitutions: HashMap<SymbolId, String>,
        bound_parameters: bool,
        trace: bool,
    ) -> Self {
        Self {
            root,
            locals: HashMap::new(),
            names_observed,
            privates: Vec::new(),
            substitutions,
            objects: HashMap::new(),
            bound_parameters,
            in_type: 0,
            trace,
            structural: false,
            suffixes: HashMap::new(),
            inline: HashMap::new(),
            classes: HashMap::new(),
            class_bytes: 0,
            class_budget_spent: false,
        }
    }
}

/// The callback a registration at `site` passes. After the title when `titled` (a hook has none):
/// the last inline function argument, else the last argument that is not an options object, a
/// literal (a timeout), a template, an array or a spread. `None` when it passes none.
pub fn callback(tree: &Tree, scopes: &Scopes, site: NodeId, titled: bool) -> Option<Callback> {
    let arguments: Vec<NodeId> = tree
        .list(site, "arguments")
        .into_iter()
        .flatten()
        .skip(usize::from(titled))
        .collect();
    if let Some(&argument) = arguments
        .iter()
        .rev()
        .find(|&&argument| tree.is_function(tree.inner(argument)))
    {
        return Some(Callback {
            argument,
            function: Some(tree.inner(argument)),
            inline: true,
        });
    }
    let argument = arguments.iter().rev().copied().find(|&argument| {
        !matches!(
            tree.kind(tree.inner(argument)),
            "ObjectExpression"
                | "ArrayExpression"
                | "Literal"
                | "TemplateLiteral"
                | "SpreadElement"
        )
    })?;
    Some(Callback {
        argument,
        function: local_function(tree, scopes, argument),
        inline: false,
    })
}

/// The function a reference to a local binding names: a function declaration, or a `const` bound
/// to a function expression or arrow.
fn local_function(tree: &Tree, scopes: &Scopes, reference: NodeId) -> Option<NodeId> {
    let reference = tree.inner(reference);
    if tree.kind(reference) != "Identifier" {
        return None;
    }
    let symbol = scopes.symbol_at(tree.span(reference).start)?;
    match scopes.symbol(symbol).declaration {
        Declaration::Function(function) => Some(function),
        Declaration::Variable(declarator)
            if tree
                .parent(declarator)
                .is_some_and(|declaration| tree.text(declaration, "kind") == Some("const")) =>
        {
            tree.child(declarator, "init")
                .map(|init| tree.inner(init))
                .filter(|&init| tree.is_function(init))
        }
        _ => None,
    }
}

/// The callback a registration passes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Callback {
    /// The argument.
    pub argument: NodeId,
    /// The function that runs: the inline function, or the local one the argument names; `None`
    /// when the argument names something declared elsewhere.
    pub function: Option<NodeId>,
    /// Whether the function is written in the argument itself.
    pub inline: bool,
}

/// Whether a body's arrow and `function` forms act on the same object, and which was written when
/// they do not. A behaviour-keyed rule agrees on this before it compares events at all: it is a
/// property of the function enclosing what the test does, not something the test does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CallbackForm {
    /// Neither form reads the function's own `this`, `arguments`, `super` or `new.target`, and it
    /// is not a generator: the two spellings run the same code.
    Interchangeable,
    /// An arrow whose body reads what only a `function` binds: the two forms differ.
    Arrow,
    /// A `function` (or a generator) whose body reads what only a `function` binds.
    Function,
}

impl CallbackForm {
    /// The token the comparison keys spell.
    pub fn token(self) -> &'static str {
        match self {
            Self::Interchangeable => "same",
            Self::Arrow => "arrow",
            Self::Function => "function",
        }
    }
}

/// Which form was written, before the body's own reads decide whether it matters.
#[derive(Clone, Copy, Debug)]
enum Written {
    Arrow,
    Function,
}

/// One caller value under the exact and literal-shape rendering policies.
#[derive(Clone, Debug)]
pub struct InvocationValue {
    /// The exact normal form of the value supplied by the caller.
    pub form: String,
    /// The same value under the literal-shape policy, computed before crossing module scopes.
    pub shape: String,
}

impl InvocationValue {
    /// Bind a proved primitive runtime value using the literal writer's exact two policies.
    /// Objects and arrays need reference identity, which primitive substitution cannot establish.
    pub fn scalar(value: &serde_json::Value) -> Option<Self> {
        if value.is_object() || value.is_array() {
            return None;
        }
        Some(Self {
            form: format!("L{value}"),
            shape: format!("L<{}>", form::literal_kind(value.clone())),
        })
    }
}

/// Normalizes the nodes of one module.
pub struct Normalizer<'s> {
    /// Actual row materialization, observed independently of count-only reads in resource tests.
    #[cfg(test)]
    pub(crate) materialized_table_rows: std::cell::Cell<usize>,
    /// Proven enclosing suite-row inputs, keyed only by this module's symbols.
    row_values: HashMap<SymbolId, crate::lang::Scalar>,
    /// Immutable parent table parameters eligible for later frame substitution.
    potential_row_bindings: HashSet<SymbolId>,
    /// Import setup safety is independent of which scalar or suite row is read first.
    scalar_imports_safe: Option<bool>,
    path: &'s Path,
    tree: &'s Tree,
    scopes: &'s Scopes,
    setting: Setting<'s>,
    structure: &'s Structure,
    /// One proved invocation boundary; ordinary nested functions remain unknown registration.
    registration_root: Option<NodeId>,
    /// The caller's owned values for this invocation's plain positional bindings.
    registration_bindings: HashMap<SymbolId, InvocationValue>,
    externals: HashMap<SymbolId, String>,
    /// The one literal assigned by every recorded write to a hook's lexical cell, if proven.
    hook_writes: HashMap<SymbolId, Option<String>>,
    /// Dynamic lexical evaluation would invalidate the recorded write set.
    hook_eval: Option<bool>,
    /// Potentially deferred runtime callbacks, computed once independently of lifecycle queries.
    hook_scheduling: Option<Vec<hooks::DeferredCallback>>,
    /// While a declaration's dependencies are listed, the outside bindings its walks read.
    discovering: Option<Vec<SymbolId>>,
    /// Whether identities are being resolved, so every read must already be named.
    resolving: bool,
    /// Whether an import is named by where it resolves rather than by what it declares: so in a
    /// module read for an export, which is not followed further.
    shallow_imports: bool,
    /// How many nodes deep the form being written is.
    nesting: usize,
    /// Whether a form written since [`Normalizer::take_truncated`] reached the depth bound.
    truncated: bool,
    /// The file's formatting, when a row title since [`Normalizer::take_unsupported_title`] was
    /// refused on it but renders under the Vitest 5 rules.
    unsupported_title: Option<crate::framework::Formatting>,
    /// Each loop or iteration callback's proved count, computed once (see [`Population`]).
    loop_counts: HashMap<NodeId, Option<u64>>,
    /// The array literal each `const` binding is proved to hold for iteration, or `None` when it
    /// is refused, computed once per binding however many loops read it.
    iterated_arrays: HashMap<SymbolId, Option<NodeId>>,
    /// Whether each enclosing function can return or throw before a site inside it.
    early_exits: HashMap<NodeId, bool>,
    /// Completed parameterization uncertainty results for this module's nodes.
    parameterization_uncertainty: RefCell<HashMap<NodeId, bool>>,
    /// How each symbol is declared, indexed the first time a row parameter is proved.
    declarations: std::cell::OnceCell<crate::lang::proof::Declarations>,
}

impl<'s> Normalizer<'s> {
    /// A normalizer for the module at `path`.
    pub fn new(
        path: &'s Path,
        parsed: &'s Parsed,
        setting: Setting<'s>,
        structure: &'s Structure,
    ) -> Self {
        Self {
            #[cfg(test)]
            materialized_table_rows: std::cell::Cell::new(0),
            row_values: HashMap::new(),
            potential_row_bindings: HashSet::new(),
            scalar_imports_safe: None,
            path,
            tree: &parsed.tree,
            scopes: &parsed.scopes,
            setting,
            structure,
            registration_root: None,
            registration_bindings: HashMap::new(),
            externals: HashMap::new(),
            hook_writes: HashMap::new(),
            hook_eval: None,
            hook_scheduling: None,
            loop_counts: HashMap::new(),
            iterated_arrays: HashMap::new(),
            early_exits: HashMap::new(),
            parameterization_uncertainty: RefCell::new(HashMap::new()),
            declarations: std::cell::OnceCell::new(),
            discovering: None,
            resolving: false,
            shallow_imports: false,
            nesting: 0,
            truncated: false,
            unsupported_title: None,
        }
    }

    /// Normalize an admitted registration invocation without treating other functions as suites.
    /// Bindings name values in this parsed module; callers must establish the invocation proof.
    pub fn for_registration(
        mut self,
        function: NodeId,
        bindings: HashMap<SymbolId, InvocationValue>,
    ) -> Self {
        self.registration_root = Some(function);
        self.registration_bindings = bindings;
        self
    }

    /// The normal form of `node`.
    pub fn of(&mut self, node: NodeId) -> String {
        self.substituted(node, HashMap::new(), false)
    }

    /// Whether a form written since the last call reached the depth bound, which reads as its
    /// position, so it can match nothing: its test is not compared, and must not read as if it were.
    pub fn take_truncated(&mut self) -> bool {
        std::mem::take(&mut self.truncated)
    }

    /// The file's formatting, when a row title rendered since the last call was refused on it
    /// only because that major's rendering is not supported yet.
    pub fn take_unsupported_title(&mut self) -> Option<crate::framework::Formatting> {
        self.unsupported_title.take()
    }

    /// [`Self::of`] with some bindings replaced by the normal form of what they are bound to, and,
    /// when `bound_parameters`, the root's parameters erased because all of them are.
    ///
    /// The outside bindings the node reads are named first, each from its own declaration: the
    /// node's walk then only looks them up, so the stack never holds two walks.
    pub fn substituted(
        &mut self,
        node: NodeId,
        substitutions: HashMap<SymbolId, String>,
        bound_parameters: bool,
    ) -> String {
        self.render(node, substitutions, bound_parameters, false)
    }

    /// The flat form with runtime literal values replaced by their kinds. Outside declarations,
    /// operation names, static module specifiers and type-level values retain their exact identities.
    /// Numeric member inputs can vary only when their uses keep them as data, not selected callees.
    pub fn shape(
        &mut self,
        node: NodeId,
        substitutions: HashMap<SymbolId, String>,
        bound_parameters: bool,
    ) -> String {
        self.render(node, substitutions, bound_parameters, true)
    }

    /// Resolves outside identities once, then renders with the chosen literal policy.
    fn render(
        &mut self,
        node: NodeId,
        substitutions: HashMap<SymbolId, String>,
        bound_parameters: bool,
        structural: bool,
    ) -> String {
        if !self.resolving && self.discovering.is_none() {
            self.discovering = Some(Vec::new());
            let _ = self.walk(node, substitutions.clone(), bound_parameters, false);
            for read in self.discovering.take().unwrap_or_default() {
                let _ = self.external(read);
            }
        }
        self.walk(node, substitutions, bound_parameters, structural)
    }

    /// A walk a caller drives and shares across renders, naming by the policy the trace reads:
    /// locals numbered at first appearance in what the caller renders, outside objects by their
    /// declaration. `node` is the root whose own declarations the walk numbers (the callback's
    /// function node, for a trace) and whose name observations it reads.
    pub(crate) fn body_walk(
        &self,
        node: NodeId,
        substitutions: HashMap<SymbolId, String>,
        bound_parameters: bool,
    ) -> Walk {
        Walk::new(
            self.tree.span(node),
            form::observes_names(self.tree, node, self.setting.dialect),
            substitutions,
            bound_parameters,
            true,
        )
    }

    /// The normal form of `node`, written in a walk the caller drives and shares across calls, so
    /// every name the caller renders comes from one numbering. Each call is its own depth count:
    /// past the writer's depth bound the position token keeps a deeper node able to stop a match
    /// but never to make one.
    pub fn form_of(&mut self, node: NodeId, walk: &mut Walk) -> String {
        let mut out = String::new();
        let saved = std::mem::replace(&mut self.nesting, 0);
        self.write_node(node, walk, &mut out);
        self.nesting = saved;
        out
    }

    /// The form of `node` as shape, apart from the walk: its locals take no number, and a local
    /// class reads as a local, so nothing here spends the class budget the events share.
    pub(crate) fn detached_shape(&mut self, node: NodeId, walk: &mut Walk) -> String {
        let locals = std::mem::take(&mut walk.locals);
        let classes = std::mem::take(&mut walk.classes);
        walk.structural = true;
        let form = self.form_of(node, walk);
        walk.structural = false;
        walk.locals = locals;
        walk.classes = classes;
        form
    }

    /// The flat form of a member read, spelled the way the writer spells one, for a substitution
    /// the tree does not hold: a destructured read standing for `object.property` renders exactly
    /// as the member access written out would.
    pub(crate) fn member_form(&mut self, object_form: &str, property: &str) -> String {
        format!(
            "(MemberExpression computed:false object:{object_form} optional:false \
             property:#{property})"
        )
    }

    /// Whether a callback's arrow and `function` forms mean the same thing here, and which one was
    /// written. An arrow does not bind `this`/`arguments` and a `function` does, so a body that
    /// reads either acts on a different object in the two forms; a generator could be constructed
    /// or have its `prototype` read, which an arrow cannot.
    pub fn callback_form(&self, function: NodeId) -> CallbackForm {
        let tree = self.tree;
        let written = match tree.kind(function) {
            "ArrowFunctionExpression" => Written::Arrow,
            _ => Written::Function,
        };
        let interchangeable = tree
            .child(function, "body")
            .is_some_and(|body| !form::binds_this(tree, self.scopes, body))
            && !tree.flag(function, "generator");
        match interchangeable {
            true => CallbackForm::Interchangeable,
            false => match written {
                Written::Arrow => CallbackForm::Arrow,
                Written::Function => CallbackForm::Function,
            },
        }
    }

    /// Whether a body reads the function's own `this`, `arguments`, `super` or `new.target`.
    pub fn binds_this(&self, body: NodeId) -> bool {
        form::binds_this(self.tree, self.scopes, body)
    }

    /// The dialect every form reads its framework knowledge from.
    pub fn dialect(&self) -> &'s Dialect {
        self.setting.dialect
    }

    /// Writes `node`'s normal form in a walk of its own.
    fn walk(
        &mut self,
        node: NodeId,
        substitutions: HashMap<SymbolId, String>,
        bound_parameters: bool,
        structural: bool,
    ) -> String {
        let mut walk = Walk::new(
            self.tree.span(node),
            form::observes_names(self.tree, node, self.setting.dialect),
            substitutions,
            bound_parameters,
            false,
        );
        walk.structural = structural;
        let mut out = String::new();
        self.write_node(node, &mut walk, &mut out);
        out
    }

    /// Whether source-sensitive assertions, unresolved member names or lossy text in the body
    /// and its local dependencies prevent a literal-shape consolidation claim.
    pub fn parameterization_uncertain(&self, node: NodeId) -> bool {
        form::parameterization_uncertain(self, node)
    }

    /// The callback the test registered at `site` passes; see [`callback`].
    pub fn callback(&self, site: NodeId) -> Option<Callback> {
        callback(self.tree, self.scopes, site, true)
    }

    /// Whether evaluating `node` may create or change an object: a call, `new`, `await` or an
    /// assignment outside a nested function, a registration function's own call excepted.
    pub fn creates(&self, node: NodeId) -> bool {
        form::creates(self, node)
    }

    /// The suite callbacks enclosing `node`, outermost first, or `None` when a function that is
    /// Whether `function` is a callback of a synchronous iteration — `cases.forEach((c) => ...)`,
    /// `xs.map(...)` — so it runs while the file registers, like the code around it.
    fn registration_time_callback(&self, function: NodeId) -> bool {
        let tree = self.tree;
        tree.outer_parent(function).is_some_and(|call| {
            tree.kind(call) == "CallExpression"
                && tree.child(call, "callee").is_some_and(|callee| {
                    let callee = tree.inner(callee);
                    tree.kind(callee) == "MemberExpression"
                        && !tree.flag(callee, "computed")
                        && matches!(
                            tree.child(callee, "property")
                                .and_then(|p| tree.text(p, "name")),
                            Some("forEach" | "map")
                        )
                })
        })
    }

    /// neither a suite body nor an iteration callback encloses it: what it registers then depends
    /// on a caller.
    pub fn suites_around(&self, node: NodeId) -> Option<Vec<NodeId>> {
        let tree = self.tree;
        let mut chain = Vec::new();
        for ancestor in tree.ancestors(node) {
            if Some(ancestor) == self.registration_root {
                break;
            }
            if !tree.is_function(ancestor) {
                continue;
            }
            if self.structure.suites.contains_key(&ancestor) {
                chain.push(ancestor);
                continue;
            }
            if !self.registration_time_callback(ancestor) {
                return None;
            }
        }
        chain.reverse();
        Some(chain)
    }

    /// The statement directly in `scope`'s body (or the program's, for `None`) that holds `node`.
    pub fn statement_in(&self, node: NodeId, scope: Option<NodeId>) -> Option<NodeId> {
        let tree = self.tree;
        let mut current = node;
        for ancestor in tree.ancestors(node) {
            let top = match scope {
                None => {
                    tree.kind(ancestor) == "Program"
                        || Some(ancestor) == self.registration_root
                        || (tree.kind(ancestor) == "BlockStatement"
                            && tree.parent(ancestor) == self.registration_root
                            && self.registration_root.is_some())
                }
                Some(scope) => {
                    ancestor == scope
                        || (tree.kind(ancestor) == "BlockStatement"
                            && tree.parent(ancestor) == Some(scope))
                }
            };
            if top {
                return Some(current);
            }
            current = ancestor;
        }
        None
    }

    /// Whether a body whose text is `body` reads state another test writes, a hook writes in a
    /// way that depends on what it held before, a hook writes outside the test's own lifecycle
    /// (another suite's hook, an after-each hook, a write not run on every pass), or a suite body
    /// writes at registration: equal text then observes different values depending on which
    /// tests ran first or in which copy. A binding every body starts from the same value of is
    /// not such state: one the body assigns before reading it, or, when `hooks_run`, one a
    /// before-each hook around it assigns. Writes through a method call, a property
    /// (`list.push`) or a function a hook creates are not seen. A benchmark passes
    /// `hooks_run: false`: Vitest 4 runs no hook around one, so a hook's reset protects nothing
    /// and only an accumulating hook write counts.
    pub fn order_dependent(&self, body: NodeId, hooks_run: bool) -> bool {
        let tree = self.tree;
        let own = tree.span(body);
        // Only what the body reads: every identifier in it, resolved once.
        let read: BTreeSet<SymbolId> = tree
            .descendants(body)
            .filter(|&node| tree.kind(node) == "Identifier")
            .filter_map(|node| match self.scopes.name_at(tree.span(node).start) {
                Some(Name::Reference(Some(symbol))) => Some(symbol),
                _ => None,
            })
            .collect();
        read.into_iter().any(|id| {
            let symbol = self.scopes.symbol(id);
            if own.contains(symbol.span)
                || self.assigned_first(id, body)
                || (hooks_run && self.reset_before_each(id, own))
            {
                return false;
            }
            // The hooks that rewrite this binding before the test, computed once per binding.
            let shields = std::cell::OnceCell::new();
            symbol.references.iter().any(|reference| {
                if !reference.write || own.contains(reference.span) {
                    return false;
                }
                if self
                    .structure
                    .tests
                    .iter()
                    .any(|test| test.contains(reference.span))
                {
                    return true;
                }
                for (&callback_function, &call) in &self.structure.suites {
                    if !tree.span(call).contains(reference.span) {
                        continue;
                    }
                    // A registration-time write: inside a suite callback's body with no function
                    // between the write and that callback — it runs once per copy, at
                    // collection, before any test. A nested function binds its own state. A
                    // write the tree holds no identifier for cannot be walked and is not one.
                    let Some(write_node) = reference.node else {
                        continue;
                    };
                    let mut registration_write = false;
                    for ancestor in tree.ancestors(write_node) {
                        if ancestor == callback_function {
                            registration_write = true;
                            break;
                        }
                        // A static field's initializer or a static block runs once when the
                        // class definition is evaluated — at registration. An instance field's
                        // initializer waits for construction.
                        if tree.kind(ancestor) == "StaticBlock" {
                            registration_write = true;
                            break;
                        }
                        if tree.kind(ancestor) == "PropertyDefinition" {
                            registration_write = tree.flag(ancestor, "static");
                            break;
                        }
                        if matches!(
                            tree.kind(ancestor),
                            "FunctionExpression"
                                | "ArrowFunctionExpression"
                                | "FunctionDeclaration"
                                | "MethodDefinition"
                        ) {
                            // A callback of a synchronous iteration (`[0].forEach(f)`) runs
                            // during registration like the code around it: keep walking.
                            if !self.registration_time_callback(ancestor) {
                                break;
                            }
                        }
                    }
                    if registration_write {
                        return true;
                    }
                }
                // Every hook whose callback holds the write: a function passed by name may be
                // registered more than once.
                let mut holding = self
                    .structure
                    .hooks
                    .iter()
                    .filter(|hook| hook.span.contains(reference.span))
                    .peekable();
                if holding.peek().is_none() {
                    return false;
                }
                reference.node.is_some_and(|node| {
                    self.accumulates(node)
                        || (hooks_run
                            && holding.any(|hook| {
                                self.hook_write_varies(hook, node, own, || {
                                    shields.get_or_init(|| self.shields(id, own)).as_slice()
                                })
                            }))
                })
            })
        })
    }

    /// Whether `hook`'s write at identifier `node` can leave the test whose body spans `test`
    /// reading a value that depends on which tests ran before it. `shields` lists the hooks
    /// around the test that rewrite the binding directly first (see [`Self::shields`]).
    fn hook_write_varies<'c>(
        &self,
        hook: &HookBody,
        node: NodeId,
        test: Span,
        shields: impl FnOnce() -> &'c [(HookTiming, Option<Span>)],
    ) -> bool {
        // Where the write runs: in the hook's own run, in a cleanup a before hook returns (Vitest
        // runs it after the test or the scope, and ignores what other hooks return), or in
        // another function the hook creates. A write through such a function happens when
        // something calls it, like a write through a method: not seen.
        let tree = self.tree;
        let mut timing = hook.timing;
        let mut runs_in = hook.callback;
        if let Some(function) = tree
            .ancestors(node)
            .take_while(|&ancestor| ancestor != hook.callback)
            .find(|&ancestor| tree.is_function(ancestor))
        {
            let returned = tree.child(hook.callback, "body").map(|b| tree.inner(b))
                == Some(function)
                || tree.parent(function).is_some_and(|parent| {
                    tree.kind(parent) == "ReturnStatement"
                        && tree.ancestors(parent).find(|&a| tree.is_function(a))
                            == Some(hook.callback)
                });
            if !returned {
                return false;
            }
            timing = match hook.timing {
                HookTiming::BeforeAll => HookTiming::AfterAll,
                HookTiming::BeforeEach => HookTiming::AfterEach,
                _ => return false,
            };
            runs_in = function;
        }
        let writer = hook.registered;
        // A hook of another suite runs around other tests, before or after this one in some
        // order the analysis does not model (shuffle, concurrency): the value varies unless a
        // hook around this test rewrites it after the writer.
        if !writer
            .function
            .is_none_or(|function| function.contains(test))
        {
            return !shields().iter().any(|&(timing, scope)| match timing {
                HookTiming::BeforeEach => true,
                // Where a helper's hooks land is unknown, so only a suite's writer is ordered.
                _ => {
                    writer.in_suite
                        && scope.is_some_and(|scope| {
                            writer
                                .function
                                .is_some_and(|writer| !scope.contains(writer))
                        })
                }
            });
        }
        let direct = self.direct_write(node, runs_in);
        // Once per scope, before or after every test in it: each test reads the same value.
        match timing {
            HookTiming::BeforeAll | HookTiming::AfterAll | HookTiming::AroundAll => false,
            HookTiming::BeforeEach | HookTiming::AroundEach => !direct,
            // After each test it restores the declared value, or a before-each hook around the
            // test rewrites it before the next one: every test starts from the same value.
            HookTiming::AfterEach => {
                !(direct && self.restores_initializer(node) && self.starts_from_initializer(node))
                    && !shields()
                        .iter()
                        .any(|&(timing, _)| timing == HookTiming::BeforeEach)
            }
            _ => true,
        }
    }

    /// Whether the write at identifier `node` runs whenever `function` does and sets a value that
    /// does not read the binding: a statement of its body (alone, in a sequence, or in a chain
    /// `a = node = value`), unless a `return` or `throw` before it leaves.
    fn direct_write(&self, node: NodeId, function: NodeId) -> bool {
        let tree = self.tree;
        if tree
            .ancestors(node)
            .take_while(|&ancestor| ancestor != function)
            .any(|ancestor| tree.is_function(ancestor))
        {
            return false;
        }
        let Some(left) = self.plain_or_destructured(node) else {
            return false;
        };
        if self.accumulates(node) || self.value_reads(node, left) {
            return false;
        }
        // Climb to the expression the statement holds; `runs_directly` takes a child of it.
        let mut child = left;
        let Some(mut top) = tree.outer_parent(left) else {
            return false;
        };
        while let Some(parent) = tree.outer_parent(top) {
            let chained = tree.kind(parent) == "AssignmentExpression"
                && tree.text(parent, "operator") == Some("=")
                && tree.child(parent, "right").map(|right| tree.inner(right)) == Some(top);
            if tree.kind(parent) != "SequenceExpression" && !chained {
                break;
            }
            child = top;
            top = parent;
        }
        self.runs_directly(child, function)
    }

    /// The before-each and before-all hooks registered around `test` that write `symbol`
    /// directly, with their scopes. A before-each one runs after any writer outside the test's
    /// scope; a before-all one runs after a writer whose suite its scope does not hold.
    fn shields(&self, symbol: SymbolId, test: Span) -> Vec<(HookTiming, Option<Span>)> {
        let mut found = Vec::new();
        for reference in &self.scopes.symbol(symbol).references {
            let Some(write) = reference.node.filter(|_| reference.write) else {
                continue;
            };
            for hook in &self.structure.hooks {
                let Registration {
                    function: scope,
                    in_suite,
                    unconditional,
                } = hook.registered;
                if in_suite
                    && unconditional
                    && matches!(hook.timing, HookTiming::BeforeEach | HookTiming::BeforeAll)
                    && hook.span.contains(reference.span)
                    && scope.is_none_or(|scope| scope.contains(test))
                    && (hook.timing == HookTiming::BeforeEach || scope.is_some())
                    && self.direct_write(write, hook.callback)
                {
                    found.push((hook.timing, scope));
                }
            }
        }
        found
    }

    /// The assignment's direct left side when the write at identifier `node` is `node = value` or
    /// a destructuring `({ node } = value)` / `[node] = value`, with no default that runs.
    fn plain_or_destructured(&self, node: NodeId) -> Option<NodeId> {
        let tree = self.tree;
        let mut at = node;
        loop {
            let parent = tree.outer_parent(at)?;
            match tree.kind(parent) {
                "AssignmentExpression" => {
                    return (tree.child(parent, "left").map(|left| tree.inner(left)) == Some(at)
                        && tree.text(parent, "operator") == Some("="))
                    .then_some(at);
                }
                "ObjectPattern" | "ArrayPattern" | "RestElement" => at = parent,
                "Property" if tree.child(parent, "value").map(|v| tree.inner(v)) == Some(at) => {
                    at = parent
                }
                _ => return None,
            }
        }
    }

    /// Whether the value assigned to `left` reads the binding written at `node` while it is
    /// evaluated (a read inside a function the value holds runs later).
    fn value_reads(&self, node: NodeId, left: NodeId) -> bool {
        let tree = self.tree;
        let Some(right) = tree
            .outer_parent(left)
            .and_then(|assignment| tree.child(assignment, "right"))
        else {
            return true;
        };
        let Some(symbol) = self.scopes.symbol_at(tree.span(node).start) else {
            return true;
        };
        self.scopes
            .symbol(symbol)
            .references
            .iter()
            .any(|reference| {
                tree.span(right).contains(reference.span)
                    && reference.node.is_some_and(|read| {
                        !tree
                            .ancestors(read)
                            .take_while(|&ancestor| ancestor != right)
                            .any(|ancestor| tree.is_function(ancestor))
                            && !tree.is_function(right)
                    })
            })
    }

    /// Whether the assignment at `target` writes the same inert value its binding is declared
    /// with: literals, and array or object literals of them.
    fn restores_initializer(&self, target: NodeId) -> bool {
        let tree = self.tree;
        let Some(symbol) = self.scopes.symbol_at(tree.span(target).start) else {
            return false;
        };
        let declared = self.scopes.symbol(symbol).span;
        // The declarator is a statement of a block around the write; its identifier's span may
        // also hold a type annotation, so it is matched by where the name starts.
        let init = tree
            .ancestors(target)
            .flat_map(|block| tree.list(block, "body").into_iter().flatten())
            .filter(|&statement| tree.kind(statement) == "VariableDeclaration")
            .flat_map(|statement| tree.list(statement, "declarations").into_iter().flatten())
            .find(|&declarator| {
                tree.child(declarator, "id").is_some_and(|id| {
                    tree.kind(id) == "Identifier" && tree.span(id).start == declared.start
                })
            });
        let declarator_found = init.is_some();
        let init = init.and_then(|declarator| tree.child(declarator, "init"));
        let value = tree
            .outer_parent(target)
            .and_then(|assignment| tree.child(assignment, "right"));
        match (init, value) {
            (Some(init), Some(value)) => self.same_inert(tree.inner(init), tree.inner(value)),
            (None, Some(value)) => declarator_found && self.global_undefined(tree.inner(value)),
            _ => false,
        }
    }

    /// Whether the first test reads the declared value of the binding written at `node`: every
    /// other write that runs before it (module code, a before-all or around-all hook)
    /// sets that value back. A before-each rewrite around the test is a shield, checked by the
    /// caller.
    fn starts_from_initializer(&self, node: NodeId) -> bool {
        let tree = self.tree;
        let Some(symbol) = self.scopes.symbol_at(tree.span(node).start) else {
            return false;
        };
        self.scopes
            .symbol(symbol)
            .references
            .iter()
            .all(|reference| {
                if !reference.write {
                    return true;
                }
                let Some(write) = reference.node else {
                    return false;
                };
                // Whether it runs before the first test without being called: module code or a
                // once-per-scope hook (a suite body's write is order-dependent already). A write
                // in another function runs when that is called, like a write through a method:
                // not seen.
                let before_first = match tree.ancestors(write).find(|&a| tree.is_function(a)) {
                    None => true,
                    Some(function) => self.structure.hooks.iter().any(|hook| {
                        hook.callback == function
                            && matches!(hook.timing, HookTiming::BeforeAll | HookTiming::AroundAll)
                    }),
                };
                write == node
                    || !before_first
                    || (self.plain_or_destructured(write).is_some()
                        && self.restores_initializer(write))
            })
    }

    /// Whether `node` is the global `undefined`, not a binding that shadows it.
    fn global_undefined(&self, node: NodeId) -> bool {
        let tree = self.tree;
        tree.kind(node) == "Identifier"
            && tree.text(node, "name") == Some("undefined")
            && matches!(
                self.scopes.name_at(tree.span(node).start),
                Some(Name::Reference(None))
            )
    }

    /// Whether `a` and `b` are the same inert value, spelled alike.
    fn same_inert(&self, a: NodeId, b: NodeId) -> bool {
        let tree = self.tree;
        let (a, b) = (tree.inner(a), tree.inner(b));
        if tree.kind(a) != tree.kind(b) {
            return false;
        }
        let pairs = |key: &str| {
            let (left, right) = (tree.list(a, key), tree.list(b, key));
            left.len() == right.len()
                && left.iter().zip(&right).all(|pair| match pair {
                    (Some(x), Some(y)) => self.same_inert(*x, *y),
                    _ => false,
                })
        };
        match tree.kind(a) {
            "Identifier" => self.global_undefined(a) && self.global_undefined(b),
            // A sign, negation or `void` of a primitive literal calls nothing; a regular
            // expression is an object, whose conversion can.
            "UnaryExpression" => {
                let operator = tree.text(a, "operator");
                matches!(operator, Some("-" | "+" | "!" | "void"))
                    && operator == tree.text(b, "operator")
                    && tree
                        .child(a, "argument")
                        .zip(tree.child(b, "argument"))
                        .is_some_and(|(x, y)| {
                            let (x, y) = (tree.inner(x), tree.inner(y));
                            tree.kind(x) == "Literal"
                                && !tree.text(x, "raw").is_some_and(|raw| raw.starts_with('/'))
                                && self.same_inert(x, y)
                        })
            }
            "Literal" => {
                tree.text(a, "raw").is_some() && tree.text(a, "raw") == tree.text(b, "raw")
            }
            "ArrayExpression" => pairs("elements"),
            "ObjectExpression" => pairs("properties"),
            "Property" => {
                !tree.flag(a, "computed")
                    && !tree.flag(b, "computed")
                    && tree.text(a, "kind") == Some("init")
                    && tree.text(b, "kind") == Some("init")
                    && tree
                        .child(a, "key")
                        .zip(tree.child(b, "key"))
                        .is_some_and(|(x, y)| {
                            let name =
                                |n: NodeId| tree.text(n, "name").or_else(|| tree.text(n, "raw"));
                            name(x).is_some() && name(x) == name(y)
                        })
                    && tree
                        .child(a, "value")
                        .zip(tree.child(b, "value"))
                        .is_some_and(|(x, y)| self.same_inert(x, y))
            }
            _ => false,
        }
    }

    /// Whether `symbol`'s first reference in the function `body` is a plain assignment, directly in
    /// its body, of a value that does not read it.
    fn assigned_first(&self, symbol: SymbolId, body: NodeId) -> bool {
        let tree = self.tree;
        let own = tree.span(body);
        let Some(first) = self
            .scopes
            .symbol(symbol)
            .references
            .iter()
            .filter(|reference| own.contains(reference.span))
            .min_by_key(|reference| reference.span.start)
        else {
            return false;
        };
        first
            .node
            .filter(|_| first.write)
            .is_some_and(|node| self.plain_assignment(node) && self.runs_directly(node, body))
    }

    /// Whether the assignment to `target` is a statement of `function`'s own body, or its concise
    /// body, so it runs whenever the function does unless a `return` or `throw` before it leaves.
    fn runs_directly(&self, target: NodeId, function: NodeId) -> bool {
        let tree = self.tree;
        let Some(assignment) = tree.outer_parent(target) else {
            return false;
        };
        let body = tree.child(function, "body");
        let direct = body.map(|body| tree.inner(body)) == Some(assignment)
            || tree
                .outer_parent(assignment)
                .filter(|statement| tree.kind(*statement) == "ExpressionStatement")
                .and_then(|statement| tree.parent(statement))
                == body;
        let start = tree.span(assignment).start;
        let leaves_before = tree
            .descendants(function)
            .take_while(|&node| tree.span(node).start < start)
            .any(|node| {
                matches!(tree.kind(node), "ReturnStatement" | "ThrowStatement")
                    && tree
                        .ancestors(node)
                        .find(|&ancestor| tree.is_function(ancestor))
                        == Some(function)
            });
        direct && !leaves_before
    }

    /// Whether a before-each hook registered around the test whose body spans `test` assigns
    /// `symbol` a value that does not read it.
    fn reset_before_each(&self, symbol: SymbolId, test: Span) -> bool {
        self.scopes
            .symbol(symbol)
            .references
            .iter()
            .any(|reference| {
                reference.write
                    && self.structure.hooks.iter().any(|hook| {
                        matches!(hook.timing, HookTiming::BeforeEach | HookTiming::AroundEach)
                            && hook.unconditional
                            && hook.span.contains(reference.span)
                            && reference.node.is_some_and(|node| {
                                self.plain_assignment(node)
                                    && self.runs_directly(node, hook.callback)
                            })
                            && hook.scope.is_none_or(|scope| scope.contains(test))
                    })
            })
    }

    /// Whether the write at identifier `node` is `node = value` with a value that does not read
    /// the binding.
    fn plain_assignment(&self, node: NodeId) -> bool {
        let tree = self.tree;
        tree.outer_parent(node).is_some_and(|parent| {
            tree.kind(parent) == "AssignmentExpression"
                && tree.child(parent, "left") == Some(node)
                && !self.accumulates(node)
        })
    }

    /// Whether the write at identifier `node` depends on the value it replaces: an update, a
    /// compound assignment, or an assignment whose value reads the same binding while it is
    /// evaluated (a read inside a function the value holds runs later, on the new value).
    fn accumulates(&self, node: NodeId) -> bool {
        let tree = self.tree;
        let Some(parent) = tree.outer_parent(node) else {
            return false;
        };
        match tree.kind(parent) {
            "UpdateExpression" => true,
            "AssignmentExpression" => {
                if tree.text(parent, "operator") != Some("=") {
                    return true;
                }
                let symbol = self.scopes.symbol_at(tree.span(node).start);
                let Some(right) = tree.child(parent, "right") else {
                    return false;
                };
                let deferred = |reference: NodeId| {
                    tree.ancestors(reference)
                        .take_while(|&ancestor| ancestor != right)
                        .any(|ancestor| tree.is_function(ancestor))
                        || tree.is_function(right)
                };
                symbol.is_some_and(|symbol| {
                    self.scopes
                        .symbol(symbol)
                        .references
                        .iter()
                        .any(|reference| {
                            tree.span(right).contains(reference.span)
                                && reference.node.is_some_and(|node| !deferred(node))
                        })
                })
            }
            _ => false,
        }
    }

    /// The statements of a suite callback's body, empty for a concise body.
    pub fn body_statements(&self, function: NodeId) -> Vec<NodeId> {
        let tree = self.tree;
        tree.child(function, "body")
            .filter(|body| tree.kind(*body) == "BlockStatement")
            .map(|body| tree.list(body, "body").into_iter().flatten().collect())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests;

impl crate::memory::HeapBytes for CallbackForm {
    /// Callback forms are inline tags, with an exhaustive match for future additions.
    fn heap_bytes(&self) -> usize {
        match self {
            Self::Interchangeable | Self::Arrow | Self::Function => 0,
        }
    }
}

impl crate::memory::HeapBytes for Exports {
    /// Retained export identities include owned paths, exported names and cached text.
    fn heap_bytes(&self) -> usize {
        // The owning Run charges the shared catalog, not each cache alias.
        let Self {
            known,
            values,
            sources: _,
        } = self;
        crate::memory::HeapBytes::heap_bytes(&*known.borrow())
            + crate::memory::HeapBytes::heap_bytes(&*values.borrow())
    }
}
