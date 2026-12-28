//! Binding setup values and checking captures in a returned factory.

use super::*;

impl Planner<'_> {
    /// Bind inert scalar/object locals evaluated once by the factory call.
    pub(super) fn bind_factory_setup(
        &mut self,
        module: Module<'_>,
        setup: &[NodeId],
        frame: &mut Frame,
    ) -> Option<()> {
        let tree = &module.parsed.tree;
        for &statement in setup {
            if tree.kind(statement) != "VariableDeclaration" {
                continue;
            }
            for declarator in tree.list(statement, "declarations").into_iter().flatten() {
                self.bind_setup_declaration(module, declarator, frame)?;
            }
        }
        Some(())
    }

    fn bind_setup_declaration(
        &mut self,
        module: Module<'_>,
        declarator: NodeId,
        frame: &mut Frame,
    ) -> Option<()> {
        let tree = &module.parsed.tree;
        let id = tree.child(declarator, "id")?;
        if tree.kind(id) != "Identifier" {
            return None;
        }
        let symbol = module.parsed.scopes.symbol_at(tree.span(id).start)?;
        let Some(init) = tree.child(declarator, "init") else {
            return Some(());
        };
        let read = normal::titles::setup_value_within(
            module.parsed,
            init,
            &frame.values,
            self.remaining_work(),
        );
        self.charge(read.spent)?;
        if read.exhausted {
            return None;
        }
        let Some(value) = read.value else {
            return Some(());
        };
        let Some(binding) = normal::InvocationValue::scalar(&value) else {
            return Some(());
        };
        self.charge(binding.form.len().saturating_add(binding.shape.len()))?;
        frame.bindings.insert(symbol, binding);
        frame.values.insert(symbol, value);
        Some(())
    }

    /// Every capture is bound or used only through proved registration transformations.
    pub(super) fn captured_values(
        &mut self,
        factory: &FactoryFrame<'_>,
        leaf: NodeId,
        derived: &DerivedModifiers,
    ) -> Option<()> {
        let parsed = factory.module.parsed;
        let frame = &factory.frame;
        let tree = &parsed.tree;
        let factory_span = tree.span(factory.plan.function);
        let leaf_span = tree.span(leaf);
        parsed.scopes.symbols().try_for_each(|symbol| {
            self.charge(1)?;
            if frame.bindings.contains_key(&symbol) {
                return Some(());
            }
            let declared = parsed.scopes.symbol(symbol);
            let declaration = parsed.scopes.declaration_node(symbol);
            if !declaration.is_some_and(|node| {
                factory_span.contains(tree.span(node)) && !leaf_span.contains(tree.span(node))
            }) {
                return Some(());
            }
            self.charge(declared.references.len().saturating_mul(2))?;
            if !declared
                .references
                .iter()
                .any(|reference| leaf_span.contains(reference.span))
            {
                return Some(());
            }
            // The derived-registration reader already proved and linked the callable.
            declared
                .references
                .iter()
                .filter(|reference| leaf_span.contains(reference.span))
                .all(|reference| {
                    reference
                        .node
                        .and_then(|node| transformation_reference(tree, node))
                        .is_some_and(|registration| derived.contains_key(&registration))
                })
                .then_some(())
        })
    }
}
