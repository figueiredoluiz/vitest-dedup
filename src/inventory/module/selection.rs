//! Structural proofs for tests in a selected collection branch.

use super::*;
use crate::lang::operands::OperandProof;

/// Shared local binding-proof work for a module's eager wrapper candidates.
const EAGER_WRAPPER_PROOF_WORK: usize = 65_536;

impl<'s> Module<'s> {
    /// The runtime non-framework source of a static module link.
    pub(super) fn static_project_module(&self, statement: NodeId) -> Option<NodeId> {
        let tree = self.tree;
        if !matches!(
            tree.kind(statement),
            "ImportDeclaration" | "ExportNamedDeclaration" | "ExportAllDeclaration"
        ) || tree.erased_declaration(statement)
        {
            return None;
        }
        tree.child(statement, "source")
            .filter(|&source| !self.literal_framework_module(source))
    }

    /// Only this provider may load project code, and known framework uses stay tracked.
    pub(super) fn isolated_builder_dependency(&self) -> Option<&'s str> {
        let tree = self.tree;
        let provider = *self.builder_provider.get_or_init(|| {
            let provider = tree
                .list(tree.root(), "body")
                .into_iter()
                .flatten()
                .find_map(|statement| self.static_project_module(statement))?;
            let spelling = tree.text(provider, "value")?;
            (!self.evaluates
                && self.registration_receivers_have_tracked_uses(|node| {
                    self.untracked_provider_link(node, spelling)
                }))
            .then_some(provider)
        });
        tree.text(provider?, "value")
    }

    /// An ordinary test from a stable named framework import with deferred body and string title.
    pub(super) fn plain_test_call(&self, call: NodeId) -> bool {
        let tree = self.tree;
        if tree.kind(call) != "CallExpression" || tree.flag(call, "optional") {
            return false;
        }
        let callee = tree.inner(self.callee(call));
        self.inline_test_arguments(call)
            && matches!(
                self.proved_registration_binding(callee),
                Some(RegistrationBinding::FrameworkImport)
            )
            && matches!(
                self.root_origin(callee),
                Some((Origin::Api(Registers::Test), _))
            )
    }

    /// A literal string title and inline callback with no other argument expressions.
    pub(super) fn inline_test_arguments(&self, call: NodeId) -> bool {
        let tree = self.tree;
        let arguments = tree.list(call, "arguments");
        let [Some(title), Some(body)] = arguments.as_slice() else {
            return false;
        };
        let title = tree.inner(*title);
        tree.kind(title) == "Literal"
            && tree.text(title, "value").is_some()
            && tree.is_function(tree.inner(*body))
    }

    /// Prove the top-level invocation of a local wrapper whose body registers one ordinary test.
    pub(super) fn has_eager_local_wrapper(&self, found: &[Found]) -> bool {
        let mut proof = OperandProof::new(self.parsed, EAGER_WRAPPER_PROOF_WORK);
        let mut bodies = HashMap::new();
        let calls: HashSet<_> = found
            .iter()
            .filter_map(|&(call, _, kind, ..)| {
                if kind != SiteKind::Wrapper(Reach::Tasks)
                    || self.top_level_statement(call).is_none()
                {
                    return None;
                }
                let body = proof.local_call_body(call)?;
                let registers = *bodies
                    .entry(body)
                    .or_insert_with(|| self.wrapper_body_registers_test(body));
                registers.then_some(call)
            })
            .collect();
        !calls.is_empty()
            && self
                .selected_module_expressions(
                    |statement| self.safe_links.contains(&statement),
                    |expression| calls.contains(&expression) || self.plain_test_call(expression),
                )
                .is_some()
    }

    /// Admit a wrapper body whose only statement is an already proved ordinary test call.
    fn wrapper_body_registers_test(&self, body: NodeId) -> bool {
        let tree = self.tree;
        let mut statements = tree.list_entries(body, "body");
        statements.len() == 1
            && statements.next().flatten().is_some_and(|statement| {
                tree.kind(statement) == "ExpressionStatement"
                    && tree
                        .child(statement, "expression")
                        .is_some_and(|expression| self.plain_test_call(tree.inner(expression)))
            })
    }

    /// Prove evaluation of a module with admitted framework and safe static project links.
    pub(super) fn selected_module_tests(&self) -> Option<ModuleExpressions> {
        self.selected_module_expressions(
            |statement| self.safe_links.contains(&statement),
            |expression| self.plain_test_call(expression),
        )
    }

    /// Select a single runtime project namespace re-export in a proved test root.
    pub(super) fn selected_root_namespace_edge(&self) -> Option<(NodeId, &'s str)> {
        let tree = self.tree;
        let mut links = tree
            .list_entries(tree.root(), "body")
            .flatten()
            .filter(|&statement| {
                tree.kind(statement) == "ExportAllDeclaration"
                    && tree.child(statement, "exported").is_some()
            })
            .filter(|statement| !self.erased_links.contains(statement))
            .filter_map(|statement| {
                self.static_project_module(statement)
                    .map(|source| (statement, source))
            });
        let (statement, source) = links.next()?;
        if links.next().is_some() {
            return None;
        }
        let source = tree.text(source, "value")?;
        let relative = source.starts_with("./") || source.starts_with("../");
        (relative
            && crate::lang::query(source).is_empty()
            && self.selects_root_namespace_load(statement))
        .then_some((statement, source))
    }

    /// Prove ordinary root collection with only the candidate and proved side-effect imports.
    fn selects_root_namespace_load(&self, link: NodeId) -> bool {
        if self.root_conditional != ConditionalLoad::None
            || self
                .loads
                .iter()
                .any(|load| !load.recorded || !matches!(load.events.paths(), Some([_])))
        {
            return false;
        }
        !self.has_untracked_loads()
            && self.selected_module_expressions(
                |statement| {
                    statement == link
                        || self.erased_links.contains(&statement)
                        || (self.safe_links.contains(&statement)
                            && self.parsed.is_bare_import(self.tree.span(statement).start))
                },
                |expression| self.plain_test_call(expression),
            ) == Some(ModuleExpressions::Unconditional)
    }

    /// Apply the existing module-completion prerequisites to an expression proof.
    fn selected_module_expressions(
        &self,
        permits_link: impl Fn(NodeId) -> bool,
        permits_expression: impl Fn(NodeId) -> bool,
    ) -> Option<ModuleExpressions> {
        if self.evaluates
            || self.setting.globals
            || !self.parsed.module_syntax_proved
            || self.setting.major == Formatting::Unmeasured
        {
            return None;
        }
        crate::lang::selected_module_expression(
            self.tree,
            &self.parsed.scopes,
            |statement| {
                permits_link(statement)
                    || (self.tree.kind(statement) == "ImportDeclaration"
                        && self.named_framework_test_import(statement))
            },
            permits_expression,
        )
        .filter(|_| {
            // Transforms may visit dead arms and deferred test bodies.
            !self.tree.nodes().any(|node| {
                matches!(self.tree.kind(node), "JSXElement" | "JSXFragment")
                    || self.is_import_meta(node)
                    || (self.tree.kind(node) == "MemberExpression"
                        && self
                            .tree
                            .child(node, "object")
                            .and_then(|receiver| self.tree.text(self.tree.inner(receiver), "name"))
                            .is_some_and(|name| self.setting.dialect.hoists(name)))
            })
        })
    }

    /// Allow only named registration or assertion imports from the framework itself.
    fn named_framework_test_import(&self, statement: NodeId) -> bool {
        let tree = self.tree;
        let dialect = self.setting.dialect;
        let specifiers = tree.list(statement, "specifiers");
        tree.child(statement, "source")
            .is_some_and(|source| self.literal_framework_module(source))
            && !specifiers.is_empty()
            && specifiers.into_iter().all(|specifier| {
                specifier.is_some_and(|specifier| {
                    tree.text(specifier, "importKind") == Some("type")
                        || (tree.kind(specifier) == "ImportSpecifier"
                            && tree.child(specifier, "imported").is_some_and(|imported| {
                                let name = export_name(tree, imported);
                                (dialect.registration(&name).is_some_and(|registration| {
                                    registration.registers == Registers::Test
                                }) || dialect.is_assertion_namespace(&name))
                                    && dialect.has_common_namespace_export(&name)
                            }))
                })
            })
    }
}
