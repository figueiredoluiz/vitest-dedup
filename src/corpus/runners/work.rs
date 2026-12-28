//! Work reservations for copies and rendered invocation inputs.

use super::*;

/// One kind of completed proof, sharing the planner's retention allowance with its sibling.
pub(super) struct TemplateCache<T> {
    pub(super) entries: HashMap<TemplateKey, Rc<T>>,
    pub(super) bytes: usize,
}

/// A completed read and the two allowances that govern work and retention.
pub(super) struct TemplateRead<'a, T> {
    pub(super) key: TemplateKey,
    pub(super) nodes: usize,
    pub(super) proof: T,
    pub(super) retained_bytes: fn(&T) -> usize,
    pub(super) remaining_work: &'a mut usize,
    pub(super) sibling_bytes: usize,
}

impl<T> TemplateCache<T> {
    /// Start an empty cache with no retained bytes.
    pub(super) fn new() -> Self {
        Self {
            entries: HashMap::new(),
            bytes: 0,
        }
    }

    /// Charge the parsed proof and retain it only within the shared ceiling.
    pub(super) fn retain(&mut self, read: TemplateRead<'_, T>) -> Option<Rc<T>> {
        let TemplateRead {
            key,
            nodes,
            proof,
            retained_bytes,
            remaining_work,
            sibling_bytes,
        } = read;
        *remaining_work = remaining_work.checked_sub(nodes)?;
        let bytes = retained_bytes(&proof)
            + key.0.capacity()
            + key.1.capacity()
            + std::mem::size_of::<(TemplateKey, Rc<T>)>()
            + 2 * std::mem::size_of::<usize>();
        let proof = Rc::new(proof);
        if bytes
            <= MAX_WORK
                .saturating_sub(self.bytes)
                .saturating_sub(sibling_bytes)
        {
            self.bytes += bytes;
            self.entries.insert(key, Rc::clone(&proof));
        }
        Some(proof)
    }
}

impl Planner<'_> {
    /// Reserve the retained factory inventory before allocating its own box.
    pub(super) fn retain_factory_inventory(&mut self, found: Inventory) -> Option<Box<Inventory>> {
        use crate::memory::HeapBytes;

        let sites = found.sites.capacity() * std::mem::size_of::<inventory::Site>()
            + found
                .sites
                .iter()
                .map(|site| {
                    site.chain.heap_bytes()
                        + site.title.heap_bytes()
                        + site.labels.capacity() * std::mem::size_of::<inventory::Label>()
                })
                .sum::<usize>();
        let escapes = found.escapes.capacity() * std::mem::size_of::<inventory::Escape>()
            + found
                .escapes
                .iter()
                .map(|escape| escape.text.capacity())
                .sum::<usize>();
        let mocks = found.in_place_mocks.capacity() * std::mem::size_of::<inventory::InPlaceMock>()
            + found
                .in_place_mocks
                .iter()
                .map(|mock| mock.callee.capacity())
                .sum::<usize>();
        let values = found.registration_values.capacity() * (std::mem::size_of::<NodeId>() + 1) * 2;
        let bytes = std::mem::size_of::<Inventory>()
            + sites
            + escapes
            + mocks
            + values
            + found.loads.capacity() * std::mem::size_of::<u32>();
        self.remaining_factory_inventory_bytes =
            self.remaining_factory_inventory_bytes.checked_sub(bytes)?;
        Some(Box::new(found))
    }

    /// Reserve a complete inventory's owned storage before cloning it.
    pub(super) fn inventory_copy_work(&mut self, found: &Inventory) -> Option<()> {
        self.charge(std::mem::size_of::<Inventory>())?;
        for cost in [
            found
                .sites
                .len()
                .saturating_mul(std::mem::size_of::<inventory::Site>()),
            found.loads.len().saturating_mul(std::mem::size_of::<u32>()),
            found
                .escapes
                .len()
                .saturating_mul(std::mem::size_of::<inventory::Escape>()),
            found
                .in_place_mocks
                .len()
                .saturating_mul(std::mem::size_of::<inventory::InPlaceMock>()),
            found
                .registration_values
                .capacity()
                .saturating_mul(std::mem::size_of::<NodeId>().saturating_add(1))
                .saturating_mul(2),
        ] {
            self.charge(cost)?;
        }
        self.inventory_payload_copy_work(found)
    }

    fn inventory_payload_copy_work(&mut self, found: &Inventory) -> Option<()> {
        if let Some(limit) = &found.import_limit {
            self.charge(limit.module.as_os_str().len())?;
        }
        for site in &found.sites {
            self.site_copy_work(site)?;
        }
        for escape in &found.escapes {
            self.charge(escape.text.len())?;
        }
        for mock in &found.in_place_mocks {
            self.charge(mock.callee.len())?;
        }
        Some(())
    }

    fn site_copy_work(&mut self, site: &inventory::Site) -> Option<()> {
        self.charge(
            site.chain
                .len()
                .saturating_mul(std::mem::size_of::<String>())
                .saturating_add(
                    site.labels
                        .len()
                        .saturating_mul(std::mem::size_of::<inventory::Label>()),
                )
                .saturating_add(site.title.as_ref().map_or(0, String::len)),
        )?;
        for member in &site.chain {
            self.charge(member.len())?;
        }
        Some(())
    }

    /// Reserve facts copied by an invocation frame or its private normalization consumer.
    pub(super) fn frame_facts_copy_work(&mut self, frame: &Frame) -> Option<()> {
        if let Some(found) = &frame.inventory {
            self.inventory_copy_work(found)?;
        }
        self.derived_copy_work(&frame.derived)
    }

    /// Reserve owned modifier storage before copying a derived map or its consumer values.
    pub(super) fn derived_copy_work(&mut self, derived: &DerivedModifiers) -> Option<()> {
        for modifiers in derived.values() {
            // Transformation proofs produce scalar scheduling chains, never table payloads.
            if modifiers.rows.is_some() {
                return None;
            }
            self.charge(
                std::mem::size_of::<(NodeId, normal::Modifiers)>()
                    .saturating_mul(2)
                    .saturating_add(modifiers.chain.len())
                    .saturating_add(modifiers.untabled.len()),
            )?;
        }
        Some(())
    }

    /// Reserve a cached leaf's vectors, parameter paths and modifiers before cloning it.
    pub(super) fn leaf_copy_work(
        &mut self,
        plan: &inventory::runners::Plan,
        derived: &DerivedModifiers,
    ) -> Option<()> {
        self.charge(
            plan.steps
                .len()
                .saturating_mul(std::mem::size_of::<inventory::runners::Step>())
                .saturating_add(
                    plan.parameters
                        .len()
                        .saturating_mul(std::mem::size_of::<inventory::runners::Parameter>()),
                ),
        )?;
        for parameter in &plan.parameters {
            self.charge(
                parameter
                    .bindings
                    .len()
                    .saturating_mul(std::mem::size_of::<inventory::runners::ParameterBinding>()),
            )?;
            for binding in &parameter.bindings {
                self.charge(
                    binding
                        .path
                        .len()
                        .saturating_mul(std::mem::size_of::<String>()),
                )?;
                for key in &binding.path {
                    self.charge(key.len())?;
                }
            }
        }
        self.derived_copy_work(derived)
    }

    /// Charge inherited storage and rendered copies before cloning or normalizing a function.
    pub(super) fn inherited_work(
        &mut self,
        parsed: &Parsed,
        function: NodeId,
        bindings: &InvocationBindings,
    ) -> Option<()> {
        let span = parsed.tree.span(function);
        let nodes = parsed.tree.descendants(function).count().saturating_add(1);
        self.charge(nodes)?;
        for (&symbol, binding) in bindings {
            let references = &parsed.scopes.symbol(symbol).references;
            self.charge(references.len().saturating_add(1))?;
            let used = references
                .iter()
                .any(|reference| span.contains(reference.span));
            self.charge(
                binding
                    .form
                    .len()
                    .saturating_add(binding.shape.len())
                    .saturating_mul(if used { nodes } else { 1 }),
            )?;
        }
        Some(())
    }
}
