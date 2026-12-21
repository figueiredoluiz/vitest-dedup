//! Runtime links that can expose framework receivers.

use super::*;

impl<'s> Module<'s> {
    /// Classify static and dynamic runtime links using the recorded summaries.
    pub(super) fn record_runtime_links(&mut self) {
        let tree = self.tree;
        for node in tree.nodes() {
            let link = match tree.kind(node) {
                "ImportDeclaration" | "ExportNamedDeclaration" | "ExportAllDeclaration" => {
                    let Some(source) = tree.child(node, "source") else {
                        continue;
                    };
                    if tree.erased_declaration(node) || self.erased_links.contains(&node) {
                        continue;
                    }
                    self.static_link(node, source)
                }
                "ImportExpression" => self.dynamic_link(node),
                _ => continue,
            };
            self.links.insert(node, link);
        }
    }

    /// A static link is trusted when its target cannot reach the framework, or was followed and
    /// proved its receivers tracked without exposing a framework value to a namespace read here.
    /// A framework re-export of the mocking namespace, or of everything, hands the importer a
    /// receiver its own mocking checks cannot see.
    fn static_link(&self, statement: NodeId, source: NodeId) -> Link {
        let tree = self.tree;
        if self.literal_framework_module(source) {
            let forwards_untracked = self.forwards_untracked_framework_receiver(statement);
            return if forwards_untracked {
                Link::Untracked
            } else {
                Link::Trusted
            };
        }
        let Some(spelling) = tree.text(source, "value") else {
            return Link::Untracked;
        };
        let namespace = tree
            .list(statement, "specifiers")
            .into_iter()
            .flatten()
            .any(|specifier| {
                tree.kind(specifier) == "ImportNamespaceSpecifier"
                    && tree.text(specifier, "importKind") != Some("type")
            });
        match self.linked.get(&statement) {
            Some(Some(linked)) => linked_link(&linked.names, namespace),
            _ if crate::lang::packages::cannot_reach_framework(spelling) => Link::Trusted,
            _ => Link::Untracked,
        }
    }

    /// A framework re-export that exposes a mock receiver to the importer.
    fn forwards_untracked_framework_receiver(&self, statement: NodeId) -> bool {
        let tree = self.tree;
        match tree.kind(statement) {
            "ExportAllDeclaration" => true,
            "ExportNamedDeclaration" => {
                let dialect = self.setting.dialect;
                specifiers(tree, statement).into_iter().any(|(local, _)| {
                    dialect.mocking_namespace.is_some()
                        && dialect.namespace(&export_name(tree, local)) == dialect.mocking_namespace
                })
            }
            _ => false,
        }
    }

    /// A dynamic import is trusted when it cannot hand back the framework's namespace. A project
    /// module is not followed: following it would spend the importer's analysis budget.
    fn dynamic_link(&self, node: NodeId) -> Link {
        let tree = self.tree;
        let retained = !self.result_is_discarded(node);
        let Some(source) = tree.child(node, "source").map(|source| tree.inner(source)) else {
            return Link::Untracked;
        };
        if self.literal_framework_module(source) {
            return if retained {
                Link::Untracked
            } else {
                Link::Trusted
            };
        }
        match (tree.kind(source), tree.text(source, "value")) {
            ("Literal", Some(spelling))
                if crate::lang::packages::cannot_reach_framework(spelling) =>
            {
                Link::Trusted
            }
            _ => Link::Untracked,
        }
    }

    /// Whether a runtime module link may hold the framework receiver out of sight.
    pub(super) fn untracked_link(&self, node: NodeId) -> bool {
        match self.tree.kind(node) {
            "ImportDeclaration"
            | "ExportNamedDeclaration"
            | "ExportAllDeclaration"
            | "ImportExpression" => self
                .links
                .get(&node)
                .is_some_and(|link| matches!(link, Link::Untracked)),
            _ => false,
        }
    }
}

/// What a followed module's export summary proves: its receivers are tracked, and, when this
/// module reads its namespace object, it exports no value that may be the framework's.
fn linked_link(exports: &HashMap<String, Export>, namespace: bool) -> Link {
    let exposes = || exports.keys().any(|name| !name.starts_with('\0'));
    if exports.contains_key(RECEIVER_TRACKED) && !(namespace && exposes()) {
        Link::Trusted
    } else {
        Link::Untracked
    }
}
