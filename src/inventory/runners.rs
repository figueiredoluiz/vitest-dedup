//! Owned registration templates, before a caller binds their inputs and context.
//!
//! A wrapper's reach says that it may register, not that expanding it is safe. This reader
//! records a bounded, ordered body and validates the modules that loading it evaluates.
//! Instantiation must still prove argument binding, nested calls and caller context.

use super::{Inventory, Setting, SiteKind};
use crate::framework::Registers;
use crate::lang::{self, Declaration, NodeId, Parsed, Sources, SymbolId};
use crate::memory::HeapBytes;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

mod body;
mod exports;
#[cfg(test)]
use body::inert_value;
use body::BodyReader;
pub(crate) use body::{inert_declaration, runtime_statements};
mod parameters;
mod reader;
mod returned;
pub(crate) use exports::{callable, immutable};
use exports::{exported, Export};
use parameters::parameters;
pub(crate) use parameters::returned_parameters;
use reader::resolved_template_with_read_budget;
pub use returned::{returned_template, ReturnedTemplate};

/// Why a runner template could not be established.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Source or a project dependency is unavailable from the selected source authority.
    Source,
    /// The parser could not read the complete module.
    Parse,
    /// The export is missing, type-only, ambiguous or cyclic.
    Export,
    /// The binding is mutable or does not name a supported synchronous function.
    Callable,
    /// Parameter binding requires defaults, rest or destructuring.
    Parameters,
    /// Importing a module may execute unaccounted effects or registrations.
    ModuleEffects,
    /// The body is not a closed sequence of supported registration operations.
    Body,
    /// An export, module or syntax walk exceeded its bound.
    Limit,
}

/// One operation that runs when a template is invoked, in execution order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// A framework registration, including a suite whose children follow it.
    Registration(NodeId, Registers),
    /// A nested wrapper call, which needs a separate invocation proof.
    Call(NodeId),
}

/// One plain positional parameter, including bounded object destructuring.
#[derive(Clone, Debug)]
pub struct Parameter {
    /// Values bound from this actual argument.
    pub bindings: Vec<ParameterBinding>,
}

/// One symbol selected from a positional value.
#[derive(Clone, Debug)]
pub struct ParameterBinding {
    /// The template-local binding receiving the selected value.
    pub symbol: SymbolId,
    /// Static object keys below the positional argument.
    pub path: Vec<String>,
    /// A literal/default expression in this template's tree.
    pub default: Option<NodeId>,
}

/// A first-party callable's owned source and ordered registration template.
///
/// This is not an admitted invocation: parameters are symbols in this module, not caller
/// values, and [`Step::Call`] requires another bounded proof before any findings can be emitted.
#[derive(Debug)]
pub struct Template {
    /// The module containing the callable, under the selected source authority.
    pub path: PathBuf,
    /// Exact bytes used to parse it, also the authority for locations and source directives.
    pub source: String,
    /// Owned tree and bindings; no parser-library node escapes this record.
    pub parsed: Parsed,
    /// The function or arrow invoked.
    pub function: NodeId,
    /// Plain positional bindings, in parameter order.
    pub parameters: Vec<Parameter>,
    /// Reachable registration operations; statements after an unconditional return are absent.
    pub steps: Vec<Step>,
    /// Project modules whose import-time behavior was checked, including re-export hops.
    pub dependencies: Vec<PathBuf>,
    /// Export-resolution steps charged to the invocation's shared depth budget.
    pub resolution_depth: usize,
    /// Every source read by this proof, for the caller's shared unique-source budget.
    pub dependency_bytes: Vec<(PathBuf, usize)>,
}

impl Template {
    /// Estimate the owned payload retained by a completed ordinary runner proof.
    pub(crate) fn retained_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + retained_module_bytes(&self.path, &self.source, &self.parsed)
            + self.steps.capacity() * std::mem::size_of::<Step>()
            + self.parameters.heap_bytes()
            + self.dependencies.heap_bytes()
            + self.dependency_bytes.heap_bytes()
    }
}

/// Estimate the owned source and parsed module retained by either callable proof.
fn retained_module_bytes(path: &PathBuf, source: &String, parsed: &Parsed) -> usize {
    path.heap_bytes() + source.capacity() + parsed.proof_bytes()
}

/// A first-party callable whose module and export path are proved, before its body is interpreted.
pub struct CallableTemplate {
    /// The resolved module.
    pub path: PathBuf,
    /// Exact parsed source.
    pub source: String,
    /// Owned tree and bindings.
    pub parsed: Parsed,
    /// The resolved implementation function.
    pub function: NodeId,
    /// Every eagerly evaluated project dependency.
    pub dependencies: Vec<PathBuf>,
    /// Export-resolution steps charged to the caller.
    pub resolution_depth: usize,
    /// Every source read by the proof.
    pub dependency_bytes: Vec<(PathBuf, usize)>,
}

/// A callable plan within an already checked module; symbols belong to that module alone.
#[derive(Clone)]
pub(crate) struct Plan {
    /// The invocation boundary, within this module's tree.
    pub function: NodeId,
    /// Plain positional parameter bindings, in call order.
    pub parameters: Vec<Parameter>,
    /// Reachable operations, in execution order.
    pub steps: Vec<Step>,
}

/// A returned-object plan within an already checked module.
pub(crate) struct ReturnedPlan {
    /// The invocation boundary, within this module's tree.
    pub function: NodeId,
    /// Plain positional parameter bindings, in call order.
    pub parameters: Vec<Parameter>,
    /// The inert object expression returned on the proved path.
    pub object: NodeId,
    /// Inert declarations evaluated once for this factory invocation.
    pub setup: Vec<NodeId>,
    /// Actual work spent proving inert setup and its returned object.
    pub work: usize,
}

/// Read a local callable without guessing that a function-local const has been initialized.
fn local_binding(parsed: &Parsed, found: &Inventory, callee: NodeId) -> Result<(), Refusal> {
    if found.import_limit.is_some() {
        return Err(Refusal::Limit);
    }
    let symbol = parsed
        .scopes
        .symbol_at(parsed.tree.span(callee).start)
        .ok_or(Refusal::Callable)?;
    let binding = parsed.scopes.symbol(symbol);
    if matches!(binding.declaration, Declaration::Variable(_)) && !binding.top_level {
        return Err(Refusal::Callable);
    }
    Ok(())
}

/// Build a direct runner plan from its checked local binding.
pub(crate) fn local(parsed: &Parsed, found: &Inventory, callee: NodeId) -> Result<Plan, Refusal> {
    local_binding(parsed, found, callee)?;
    let function = callable(parsed, callee, None)?;
    let parameters = parameters(parsed, function, found.direct_eval)?;
    let steps = BodyReader { parsed, found }.steps(function)?;
    Ok(Plan {
        function,
        parameters,
        steps,
    })
}

/// Read a local callable whose only runtime work before returning is inert construction.
pub(crate) fn returned_local(
    parsed: &Parsed,
    found: &Inventory,
    callee: NodeId,
    budget: usize,
) -> Result<ReturnedPlan, Refusal> {
    local_binding(parsed, found, callee)?;
    let tree = &parsed.tree;
    let before = tree.span(callee).start;
    let function = callable(parsed, callee, Some(before))?;
    let function_span = tree.span(function);
    if parsed.scopes.symbols().any(|symbol| {
        let binding = parsed.scopes.symbol(symbol);
        matches!(
            binding.declaration,
            Declaration::Variable(_) | Declaration::Class(_)
        ) && !function_span.contains(binding.span)
            && binding
                .references
                .iter()
                .any(|reference| function_span.contains(reference.span))
            && parsed
                .scopes
                .declaration_node(symbol)
                .is_none_or(|node| tree.span(node).end > before)
    }) {
        return Err(Refusal::Callable);
    }
    let parameters = returned_parameters(parsed, function, found.direct_eval)?;
    let (object, setup, work) =
        returned::returned_object(parsed, function, &parameters[..], budget)?;
    Ok(ReturnedPlan {
        function,
        parameters,
        object,
        setup,
        work,
    })
}

/// An export lookup in one source authority under a fixed inventory setting.
pub(crate) struct TemplateRequest<'a> {
    /// The source and resolver view used for the whole proof.
    pub sources: &'a Sources,
    /// The first module in the export walk.
    pub path: &'a Path,
    /// The module export to resolve.
    pub export: &'a str,
    /// The caller's dialect, globals, root, and formatting major.
    pub setting: Setting<'a>,
}

/// Read a named or default first-party runner through one explicit source authority.
///
/// Every re-export hop and eagerly loaded project dependency is checked before returning a
/// template. Uncertainty returns a refusal, never a partial registration sequence.
pub fn template(
    sources: &Sources,
    path: &Path,
    export: &str,
    setting: Setting<'_>,
) -> Result<Template, Refusal> {
    template_with_read_budget(
        TemplateRequest {
            sources,
            path,
            export,
            setting,
        },
        None,
    )
}

/// Build an ordinary runner while charging each imported source parse to the caller.
pub(crate) fn template_with_read_budget(
    request: TemplateRequest<'_>,
    remaining: Option<&mut usize>,
) -> Result<Template, Refusal> {
    let resolved = resolved_template_with_read_budget(request, remaining)?;
    let parameters = parameters(
        &resolved.parsed,
        resolved.function,
        resolved.found.direct_eval,
    )?;
    let body = BodyReader {
        parsed: &resolved.parsed,
        found: &resolved.found,
    };
    let steps = body.steps(resolved.function)?;
    let callable = resolved.into_callable();
    Ok(Template {
        path: callable.path,
        source: callable.source,
        parsed: callable.parsed,
        function: callable.function,
        parameters,
        steps,
        dependencies: callable.dependencies,
        resolution_depth: callable.resolution_depth,
        dependency_bytes: callable.dependency_bytes,
    })
}

/// Read a factory within the source allowance, returning its inventory when it needed no project view.
pub(crate) fn factory_template(
    request: TemplateRequest<'_>,
    remaining: &mut usize,
) -> Result<(ReturnedTemplate<Parameter>, Option<Inventory>), Refusal> {
    let mut resolved = resolved_template_with_read_budget(request, Some(&mut *remaining))?;
    let parameters = returned_parameters(
        &resolved.parsed,
        resolved.function,
        resolved.found.direct_eval,
    )?;
    let inventory = resolved
        .inventory_source_local
        .then(|| std::mem::take(&mut resolved.found));
    let template = returned::prove_template(resolved, parameters, *remaining)?;
    Ok((template, inventory))
}

/// Resolve a first-party callable while retaining its exact implementation for a specialized
/// bounded body proof.
pub fn callable_template(
    sources: &Sources,
    path: &Path,
    export: &str,
    setting: Setting<'_>,
) -> Result<CallableTemplate, Refusal> {
    Ok(resolved_template(sources, path, export, setting)?.into_callable())
}

/// Resolve a specialized callable while charging its source parses to the caller.
pub(crate) fn callable_template_with_read_budget(
    request: TemplateRequest<'_>,
    remaining: &mut usize,
) -> Result<CallableTemplate, Refusal> {
    Ok(resolved_template_with_read_budget(request, Some(remaining))?.into_callable())
}

/// Resolved source/module facts, before parameter and registration-body admission.
struct ResolvedTemplate {
    path: PathBuf,
    source: String,
    parsed: Parsed,
    function: NodeId,
    found: Inventory,
    inventory_source_local: bool,
    dependencies: HashSet<PathBuf>,
    resolution_depth: usize,
    dependency_bytes: HashMap<PathBuf, usize>,
}

impl ResolvedTemplate {
    /// Move checked callable metadata into its owned result with stable dependency order.
    fn into_callable(self) -> CallableTemplate {
        let mut dependencies: Vec<_> = self.dependencies.into_iter().collect();
        dependencies.sort();
        CallableTemplate {
            path: self.path,
            source: self.source,
            parsed: self.parsed,
            function: self.function,
            dependencies,
            resolution_depth: self.resolution_depth,
            dependency_bytes: self.dependency_bytes.into_iter().collect(),
        }
    }
}

/// Resolve a callable and retain the completed dependency and inventory proof.
fn resolved_template(
    sources: &Sources,
    path: &Path,
    export: &str,
    setting: Setting<'_>,
) -> Result<ResolvedTemplate, Refusal> {
    resolved_template_with_read_budget(
        TemplateRequest {
            sources,
            path,
            export,
            setting,
        },
        None,
    )
}

/// Read one returned-object leaf as an ordinary registration template.
pub(crate) fn returned_leaf(
    parsed: &Parsed,
    found: &Inventory,
    function: NodeId,
) -> Result<Plan, Refusal> {
    let parameters = returned_parameters(parsed, function, found.direct_eval)?;
    let steps = BodyReader { parsed, found }.steps(function)?;
    Ok(Plan {
        function,
        parameters,
        steps,
    })
}

#[cfg(test)]
mod tests;
