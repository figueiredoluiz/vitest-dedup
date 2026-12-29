//! Bounded local intrinsic facts shared across repeated invocation frames.

use super::*;
use inventory::lifecycle::MockEffects;

impl Planner<'_> {
    /// Cache hits preserve the recorded runtime callback authority and spend only lookup work.
    pub(super) fn mock_effects(
        &mut self,
        module: Module<'_>,
        found: &Inventory,
    ) -> Option<Rc<MockEffects>> {
        if !found.setup_access {
            return Some(Rc::new(MockEffects::default()));
        }
        let callbacks = MockEffects::runtime_callbacks(module.parsed, found);
        self.charge(
            callbacks
                .len()
                .checked_mul(std::mem::size_of::<NodeId>())?
                .checked_add(module.path.as_os_str().len())?,
        )?;
        let key = (module.path.to_path_buf(), callbacks);
        if let Some(facts) = self.mock_facts.get(&key) {
            return Some(Rc::clone(facts));
        }
        let nodes = module.parsed.tree.nodes().count();
        self.charge(nodes.checked_mul(64)?.checked_add(module.source.len())?)?;
        let facts = MockEffects::read(
            inventory::Input::new(
                module.path,
                module.source,
                module.parsed,
                inventory::Setting {
                    dialect: self.setting.dialect,
                    globals: self.setting.globals,
                    root: self.setting.root,
                    major: self.setting.formatting,
                },
            ),
            &key.1,
        );
        self.charge(facts.retained_bytes())?;
        let facts = Rc::new(facts);
        self.mock_facts.insert(key, Rc::clone(&facts));
        Some(facts)
    }
}
