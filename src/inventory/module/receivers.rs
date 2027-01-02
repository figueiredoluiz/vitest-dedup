//! Proofs about uses of framework registration receivers.

use super::*;

impl<'s> Module<'s> {
    /// Discharge only named mock capability; module and body effects need separate proofs.
    pub(super) fn runner_setup_access(&self, access: bool) -> bool {
        // Namespace imports remain capabilities, so this local proof does not need import
        // origins. Check that boundary before consulting receiver uses in either consumer.
        access
            && (crate::inventory::setup::with_tracked_mocking(self.parsed, self.setting)
                || self.has_untracked_loads()
                || !self.framework_mocking_uses_are_tracked())
    }

    /// Every runtime holder of the framework receiver this module can run is tracked: its own
    /// uses, and every module it loads. Computed once, after origins settle.
    pub(super) fn receivers_tracked(&mut self) -> bool {
        if let Some(known) = self.receivers {
            return known;
        }
        let tracked = !self.evaluates
            && self
                .registration_receivers_have_tracked_uses(|node| self.untracked_link(node), None);
        self.receivers = Some(tracked);
        tracked
    }

    /// A default member snapshot may read the receiver once without returning the receiver itself.
    pub(super) fn default_member_receiver_is_tracked(&self, member: NodeId) -> bool {
        !self.evaluates
            && self.registration_receivers_have_tracked_uses(
                |node| self.untracked_link(node),
                Some(member),
            )
    }

    /// A registration receiver may be changed when it is written or passed to untracked code.
    pub(super) fn registration_receivers_have_tracked_uses(
        &self,
        untracked_link: impl Fn(NodeId) -> bool,
        default_member: Option<NodeId>,
    ) -> bool {
        let tree = self.tree;
        if !self.mocking_receivers_have_tracked_uses()
            || tree
                .nodes()
                .any(|node| self.untracked_local_access(node) || untracked_link(node))
        {
            return false;
        }
        let metadata_reads = tree.nodes().filter(|&read| {
            self.setting.dialect.in_source_member.is_some() && self.is_import_meta(read)
        });
        self.registration_reads().chain(metadata_reads).all(|read| {
            self.registration_receiver_use_is_tracked(read)
                || default_member.is_some_and(|member| self.reads_default_member(read, member))
        })
    }

    /// Allow only the use that reads the already-proved default member expression.
    fn reads_default_member(&self, read: NodeId, member: NodeId) -> bool {
        let (value, role) = self.registration_read_use(read);
        role == ValueRole::Exported && self.tree.inner(value) == member
    }

    /// Require tracked uses of the mocking receiver and framework namespaces that expose it.
    pub(super) fn framework_mocking_uses_are_tracked(&self) -> bool {
        self.mocking_receivers_have_tracked_uses()
            && self
                .registration_reads()
                .filter(|&read| matches!(self.root_origin(read), Some((Origin::Namespace, _))))
                .all(|read| self.registration_receiver_use_is_tracked(read))
    }

    /// Whether evaluation may run hoisted calls or loads outside the static dependency proof.
    pub(super) fn has_untracked_loads(&self) -> bool {
        self.tree
            .nodes()
            .any(|node| self.hoisted_by_spelling(node) || self.untracked_runtime_access(node))
    }

    /// Whether this read keeps the framework receiver within the understood uses.
    fn registration_receiver_use_is_tracked(&self, read: NodeId) -> bool {
        let tree = self.tree;
        let (value, role) = self.registration_read_use(read);
        let Some(use_site) = tree.parent(value) else {
            return false;
        };
        match role {
            ValueRole::Callee(CalleeLinkKind::Call | CalleeLinkKind::Tagged) => {
                tree.inner(value) == read || self.registration_member_path_is_known(value)
            }
            ValueRole::Initializer => self.tracked_registration_initializer(read, use_site),
            ValueRole::UnaryOperand => {
                matches!(
                    tree.text(use_site, "operator"),
                    Some("typeof" | "void" | "!")
                )
            }
            ValueRole::Other if tree.kind(use_site) == "IfStatement" => {
                self.is_import_meta(read)
                    && tree.child(use_site, "test") == Some(value)
                    && matches!(
                        self.root_origin(tree.inner(value)),
                        Some((Origin::Namespace, _))
                    )
            }
            _ => false,
        }
    }

    /// A local initializer may retain the receiver without exporting its namespace.
    fn tracked_registration_initializer(&self, read: NodeId, declarator: NodeId) -> bool {
        let tree = self.tree;
        let exports_namespace = matches!(self.root_origin(read), Some((Origin::Namespace, _)))
            && tree.parent(declarator).is_some_and(|decl| {
                tree.parent(decl)
                    .is_some_and(|parent| tree.kind(parent) == "ExportNamedDeclaration")
            });
        !exports_namespace
            && tree
                .child(declarator, "id")
                .filter(|&id| tree.kind(id) == "Identifier")
                .and_then(|id| self.declares(id))
                .is_some_and(|symbol| self.origins.contains_key(&symbol))
    }

    /// A call must use a known registration path or select an assertion from the namespace.
    fn registration_member_path_is_known(&self, value: NodeId) -> bool {
        let Some((origin, _, steps)) = self.chain(value) else {
            return false;
        };
        let dialect = self.setting.dialect;
        let steps = match origin {
            Origin::Api(_) => steps.as_slice(),
            Origin::Namespace => match steps.split_first() {
                Some((Step::Member(name), _)) if dialect.is_assertion_namespace(name) => {
                    return true
                }
                Some((Step::Member(name), rest)) if dialect.registration(name).is_some() => rest,
                _ => return false,
            },
            _ => return false,
        };
        steps.iter().all(|step| {
            matches!(step, Step::Member(name)
                if dialect.chain_member(name).is_some() || dialect.test_member(name).is_some())
        })
    }

    /// Whether any module link other than the builder's provider may load project code.
    pub(super) fn untracked_provider_link(&self, node: NodeId, builder_provider: &str) -> bool {
        let tree = self.tree;
        match tree.kind(node) {
            "ImportDeclaration" | "ExportNamedDeclaration" | "ExportAllDeclaration" => self
                .static_project_module(node)
                .is_some_and(|source| tree.text(source, "value") != Some(builder_provider)),
            "ImportExpression" => {
                !tree
                    .child(node, "source")
                    .is_some_and(|source| self.literal_framework_module(source))
                    || !self.result_is_discarded(node)
            }
            _ => false,
        }
    }

    /// Whether a load or global access can change the framework outside the static proof.
    fn untracked_runtime_access(&self, node: NodeId) -> bool {
        let tree = self.tree;
        match tree.kind(node) {
            "ImportExpression" => {
                !tree
                    .child(node, "source")
                    .is_some_and(|source| self.literal_framework_module(source))
                    || !self.result_is_discarded(node)
            }
            "TSImportEqualsDeclaration" => tree.text(node, "importKind") != Some("type"),
            "Identifier" if tree.text(node, "name") == Some("require") => {
                self.parsed.scopes.is_global_at(tree.span(node).start)
            }
            "Identifier" if self.setting.globals && self.global_object(node) => {
                self.parsed.scopes.is_global_at(tree.span(node).start)
            }
            _ => false,
        }
    }

    /// Whether a local access may replace or hand out the framework receiver.
    fn untracked_local_access(&self, node: NodeId) -> bool {
        let tree = self.tree;
        match tree.kind(node) {
            "TSImportEqualsDeclaration" => tree.text(node, "importKind") != Some("type"),
            "Identifier" => self.untracked_local_name(node),
            "MemberExpression" => self.names_api_global(member_name(tree, node)),
            _ => false,
        }
    }

    /// A free name that can load code or expose the framework receiver.
    fn untracked_local_name(&self, node: NodeId) -> bool {
        let name = self.tree.text(node, "name");
        // This includes uses a direct eval check misses, such as `(0, eval)(...)`.
        if matches!(name, Some("require" | "eval" | "Function")) || self.names_api_global(name) {
            return self.runtime_global(node);
        }
        // Without globals, a static member read of another name is safe.
        self.global_object(node)
            && self.runtime_global(node)
            && (self.setting.globals || !self.reads_other_global_member(node))
    }

    /// Whether `node` reads a name no scope declares, outside a type position.
    fn runtime_global(&self, node: NodeId) -> bool {
        !self.type_name(node) && self.parsed.scopes.is_global_at(self.tree.span(node).start)
    }

    /// Whether the identifier `node` names a type, which erasure removes: `cb: Function`,
    /// `typeof run`, `implements`, or the head of a qualified name in one.
    pub(super) fn type_name(&self, node: NodeId) -> bool {
        let tree = self.tree;
        let mut name = node;
        while let Some(parent) = tree
            .parent(name)
            .filter(|&p| tree.kind(p) == "TSQualifiedName")
        {
            name = parent;
        }
        tree.parent(name).is_some_and(|parent| {
            matches!(
                tree.kind(parent),
                "TSTypeReference" | "TSTypeQuery" | "TSClassImplements" | "TSInterfaceHeritage"
            )
        })
    }

    /// Whether the global object `node` is the object of a static member read naming anything but
    /// the API global or the global object again.
    fn reads_other_global_member(&self, node: NodeId) -> bool {
        let tree = self.tree;
        tree.outer_parent(node).is_some_and(|parent| {
            tree.kind(parent) == "MemberExpression"
                && !tree.flag(parent, "computed")
                && tree
                    .child(parent, "object")
                    .map(|object| tree.inner(object))
                    == Some(node)
                && member_name(tree, parent).is_some_and(|name| {
                    !self.names_api_global(Some(name)) && !GLOBAL_OBJECTS.contains(&name)
                })
        })
    }

    /// Whether `name` is the global that holds the framework's API namespace.
    fn names_api_global(&self, name: Option<&str>) -> bool {
        name.is_some() && name == self.setting.dialect.api_global
    }

    /// A literal module reference to the dialect's own framework package.
    pub(super) fn literal_framework_module(&self, source: NodeId) -> bool {
        let tree = self.tree;
        let source = tree.inner(source);
        tree.kind(source) == "Literal"
            && tree
                .text(source, "value")
                .is_some_and(|value| self.setting.dialect.is_api_module(value))
    }

    /// A discarded bare or awaited result cannot supply a local receiver alias.
    pub(super) fn result_is_discarded(&self, node: NodeId) -> bool {
        let tree = self.tree;
        tree.outer_parent(node)
            .and_then(|parent| {
                if tree.kind(parent) == "AwaitExpression" {
                    tree.outer_parent(parent)
                } else {
                    Some(parent)
                }
            })
            .is_some_and(|statement| tree.kind(statement) == "ExpressionStatement")
    }

    /// The use of a registration read after following transparent wrappers and callee members.
    pub(super) fn registration_read_use(&self, read: NodeId) -> (NodeId, ValueRole<'s>) {
        let tree = self.tree;
        let mut current = read;
        while let Some(parent) = tree.parent(current) {
            let role = value_role(tree, parent, current);
            if !matches!(
                role,
                ValueRole::Transparent | ValueRole::Callee(CalleeLinkKind::Member(_))
            ) {
                return (current, role);
            }
            current = parent;
        }
        (current, ValueRole::Other)
    }
}
