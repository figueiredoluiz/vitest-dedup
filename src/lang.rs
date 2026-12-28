//! JavaScript and TypeScript as the analyzer reads them: an owned syntax tree, its scopes, module
//! resolution and positions.
//!
//! The only module tree that imports an `oxc_*` crate. The tree is the ESTree serialization of oxc's AST, with parent links
//! and node ids; everything above reads that published vocabulary through [`Tree`] and [`Scopes`]
//! and knows nothing of tests.

mod build;
mod calls;
mod completion;
pub(crate) mod js_text;
pub(crate) mod limits;
pub(crate) mod manifest_fs;
mod nuxt;
pub(crate) mod operands;
mod ownership;
pub(crate) mod packages;
pub(crate) mod proof;
mod resolve;
mod scalar;
mod scopes;
mod sources;
mod syntax;
pub mod text;
mod tree;

pub use calls::call_completes_inertly;
pub use completion::completes_inertly;
pub(crate) use completion::{
    fresh_loop_binding, primitive, selected_module_expression, ModuleExpressions,
};
pub(crate) use ownership::CollectionOwner;
pub use resolve::{
    classify_tsconfig_gap, confinement_refusals, manifest_refusals, resolve, resolve_file,
    take_confinement_refusal, take_manifest_refusal, take_package_gaps, take_tsconfig_gaps,
    ResolutionGaps, TsconfigGap,
};
pub(crate) use resolve::{take_recorded_tsconfig_gaps, traversal_refusals, TsconfigGapDetails};
pub use scalar::Scalar;
pub use scopes::{Declaration, Imported, Name, Reference, Scopes, Symbol, SymbolId};
pub(crate) use sources::query;
pub use sources::{SourceKind, SourceTree, Sources};
pub use syntax::{bound_symbols, export_name, member_name, property_name, uses_receiver};
pub(crate) use syntax::{
    callee_link, fresh_array_own_slot, fresh_object_own_field, logical_results, value_role,
    CalleeLinkKind, ValueRole,
};
pub use tree::{Field, NodeId, Span, Tree};

use std::path::Path;

/// The selected TypeScript options relevant to static import emission.
#[derive(Debug, Default)]
pub(crate) struct EmitOptions {
    pub(crate) verbatim: bool,
    pub(crate) jsx: Option<String>,
    pub(crate) factory: Option<String>,
    pub(crate) fragment: Option<String>,
    pub(crate) decorator_metadata: bool,
}

/// A parsed module.
#[derive(Debug)]
pub struct Parsed {
    /// The syntax tree.
    pub tree: Tree,
    /// Its bindings and references.
    pub scopes: Scopes,
    /// Whether the parser read TypeScript syntax.
    pub typescript: bool,
    /// Import bindings used implicitly by a JSX factory or fragment.
    pub(crate) jsx_imports: [Option<SymbolId>; 2],
    /// Errors the parser recovered from; the tree holds what parsed.
    pub parse_errors: usize,
    /// Whether the bounded syntax checks support the isolated module evaluation proof.
    pub(crate) module_syntax_proved: bool,
    /// Whether this parse actually enabled the semantic early-error checker.
    #[cfg(test)]
    pub(crate) syntax_check_attempted: bool,
    /// Sorted start offsets of bare side-effect imports in a module with proved syntax.
    pub(crate) bare_imports: Vec<u32>,
}

impl Parsed {
    /// Whether `start` is the span start of a bare side-effect import (`import './dep'`).
    pub(crate) fn is_bare_import(&self, start: u32) -> bool {
        self.bare_imports.binary_search(&start).is_ok()
    }

    /// Bound retained proof syntax/scopes, reserving all possible receiver-memo entries too.
    pub(crate) fn proof_bytes(&self) -> usize {
        self.tree
            .proof_bytes()
            .saturating_add(self.scopes.proof_bytes())
            .saturating_add(
                self.bare_imports
                    .capacity()
                    .saturating_mul(std::mem::size_of::<u32>()),
            )
            .saturating_add(
                self.tree
                    .nodes()
                    .count()
                    .saturating_mul(2)
                    .saturating_add(3)
                    .saturating_mul(std::mem::size_of::<(NodeId, bool)>()),
            )
    }
}

/// Why a module has no tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The file extension is not a JavaScript or TypeScript source type.
    UnsupportedSource,
    /// The parser could not recover a program.
    Fatal,
    /// The source is past the size or nesting the parser is given.
    SourceLimit,
}

/// Parses `source`, read from `path`, whose extension decides the language.
pub fn parse(path: &Path, source: &str) -> Result<Parsed, Refusal> {
    parse_with_emit(path, source, &EmitOptions::default(), false)
}

/// Parses a bundled configuration, whose loader transforms `.cts` before evaluating it.
pub(crate) fn parse_bundled_config(path: &Path, source: &str) -> Result<Parsed, Refusal> {
    parse_with_emit(path, source, &EmitOptions::default(), true)
}

/// Parses a project module with JSX options selected from the same view as its imports.
pub(crate) fn parse_project(
    path: &Path,
    source: &str,
    sources: &Sources,
    root: &Path,
) -> Result<Parsed, Refusal> {
    let emit = if path.extension().is_some_and(|extension| extension == "tsx") {
        sources.emit_options(path, root).unwrap_or_default()
    } else {
        EmitOptions::default()
    };
    parse_with_emit(path, source, &emit, false)
}

/// Builds the parser's owned output on its dedicated, bounded stack.
fn parse_with_emit(
    path: &Path,
    source: &str,
    emit: &EmitOptions,
    bundled_config: bool,
) -> Result<Parsed, Refusal> {
    // Parsing, serialization and tree building recurse with the source's nesting: see
    // [`limits::PARSE_STACK_BYTES`].
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name("vitest-dedup-parse".to_owned())
            .stack_size(limits::PARSE_STACK_BYTES)
            .spawn_scoped(scope, || build::parse(path, source, emit, bundled_config))
            .map_err(|_| Refusal::Fatal)?
            .join()
            .unwrap_or(Err(Refusal::Fatal))
    })
}

/// Line starts of a source, for turning byte offsets into positions.
#[derive(Debug)]
pub struct Lines {
    starts: Vec<u32>,
}

impl Lines {
    /// The line starts of `source`.
    pub fn new(source: &str) -> Self {
        let mut starts = vec![0];
        starts.extend(
            source
                .bytes()
                .enumerate()
                .filter(|(_, byte)| *byte == b'\n')
                .map(|(index, _)| index as u32 + 1),
        );
        Self { starts }
    }

    /// Allocated bytes for the line starts, including spare capacity.
    pub(crate) fn heap_bytes(&self) -> usize {
        self.starts.capacity() * std::mem::size_of::<u32>()
    }

    /// The 1-based line of a byte offset.
    pub fn line(&self, offset: u32) -> u32 {
        match self.starts.binary_search(&offset) {
            Ok(exact) => exact as u32 + 1,
            Err(next) => next as u32,
        }
    }

    /// The 1-based line and UTF-16 column of a byte offset into `source`, the unit Vitest reports.
    pub fn position(&self, source: &str, offset: u32) -> (u32, u32) {
        let line = self.line(offset);
        let start = self.starts[line as usize - 1] as usize;
        let column = source
            .get(start..offset as usize)
            .unwrap_or_default()
            .encode_utf16()
            .count();
        (line, column as u32 + 1)
    }
}

// Unproved dependencies skip the relative-source uniqueness check at their link admission, and
// candidate-less roots skip the transform-config lookup, so the corpus tests can bound how often
// this metadata work runs. Thread-local like the other analysis counters, so parallel tests never
// count each other's work.
#[cfg(test)]
thread_local! {
    pub(crate) static OWNER_ANCESTOR_STEPS: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
    pub(crate) static UNIQUE_RELATIVE_CHECKS: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
    pub(crate) static TRANSFORM_KNOWN_CHECKS: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod tests;
