//! Proofs for returned leaves that register through a derived test function.

pub(super) mod syntax;

use super::*;
use syntax::{
    imported_callable, local_callable, registration_transform, transform_condition,
    transformation_return,
};

pub(super) struct Leaf<'a> {
    pub module: Module<'a>,
    pub found: &'a Inventory,
    pub function: NodeId,
    pub frame: &'a Frame,
    pub depth: usize,
}

pub(super) type DerivedModifiers = HashMap<NodeId, normal::Modifiers>;
pub(super) type LeafPlan = (inventory::runners::Plan, DerivedModifiers);

struct ImportedTransform {
    import: NodeId,
    imported: Imported,
    depth: usize,
}

struct Transform<'a> {
    module: Module<'a>,
    found: &'a Inventory,
    function: NodeId,
    binding_function: NodeId,
    bindings: HashMap<SymbolId, normal::InvocationValue>,
    values: HashMap<SymbolId, Value>,
}

impl Planner<'_> {
    /// Read a direct leaf template, or one whose only operations are proved derived test calls.
    pub(super) fn returned_leaf_plan(
        &mut self,
        input: Leaf<'_>,
        run: &mut Run,
    ) -> Option<LeafPlan> {
        let Leaf {
            module,
            found,
            function,
            ..
        } = input;
        if let Ok(plan) = inventory::runners::returned_leaf(module.parsed, found, function) {
            if plan
                .steps
                .iter()
                .all(|step| !matches!(step, inventory::runners::Step::Call(_)))
            {
                return Some((plan, HashMap::new()));
            }
        }
        self.derived_leaf_plan(input, run)
    }

    fn derived_leaf_plan(&mut self, input: Leaf<'_>, run: &mut Run) -> Option<LeafPlan> {
        let Leaf {
            module,
            found,
            function,
            ..
        } = input;
        let parsed = module.parsed;
        let tree = &parsed.tree;
        let parameters =
            inventory::runners::returned_parameters(parsed, function, found.direct_eval).ok()?;
        let body = tree.child(function, "body")?;
        let statements = if tree.kind(body) == "BlockStatement" {
            tree.list(body, "body").into_iter().flatten().collect()
        } else {
            vec![body]
        };
        let mut steps = Vec::new();
        let mut derived = HashMap::new();
        for statement in statements {
            if tree.erased_declaration(statement) || tree.kind(statement) == "EmptyStatement" {
                continue;
            }
            let call = wrapper_statement(tree, found, statement)?;
            let modifiers = self.derived_registration(&input, call, run)?;
            steps.push(inventory::runners::Step::Registration(
                call,
                Registers::Test,
            ));
            derived.insert(call, modifiers);
        }
        (!steps.is_empty()).then_some((
            inventory::runners::Plan {
                function,
                parameters,
                steps,
            },
            derived,
        ))
    }

    /// Resolve a proved derived registration through its local or imported transform.
    fn derived_registration(
        &mut self,
        input: &Leaf<'_>,
        call: NodeId,
        run: &mut Run,
    ) -> Option<normal::Modifiers> {
        let Leaf {
            module,
            found,
            frame,
            depth,
            ..
        } = *input;
        let parsed = module.parsed;
        let transform = registration_transform(parsed, self.setting.dialect, call)?;
        if let Some(function) = local_callable(parsed, transform, 8) {
            return self.transformation_modifiers(Transform {
                module,
                found,
                function,
                binding_function: frame.function,
                bindings: frame.bindings.clone(),
                values: frame.values.clone(),
            });
        }
        let (import, imported) = imported_callable(parsed, transform, 8)?;
        self.imported_transformation(
            module,
            ImportedTransform {
                import,
                imported,
                depth,
            },
            run,
        )
    }

    fn imported_transformation(
        &mut self,
        module: Module<'_>,
        input: ImportedTransform,
        run: &mut Run,
    ) -> Option<normal::Modifiers> {
        let ImportedTransform {
            import,
            imported,
            depth,
        } = input;
        let name = match imported {
            Imported::Named(name) => name,
            Imported::Default => "default".to_owned(),
            Imported::Namespace => return None,
        };
        let helper = self.imported_source(module, import, run)?;
        let template = inventory::runners::callable_template_with_read_budget(
            inventory::runners::TemplateRequest {
                sources: &run.sources,
                path: &helper,
                export: &name,
                setting: self.inventory_setting(),
            },
            &mut self.remaining_work,
        )
        .ok()?;
        depth.checked_sub(template.resolution_depth)?;
        self.admit_dependencies(&template.dependency_bytes, &template.dependencies, run)?;
        let helper = Module {
            path: &template.path,
            source: &template.source,
            parsed: &template.parsed,
        };
        let found = self.inventory(helper, run)?;
        self.transformation_modifiers(Transform {
            module: helper,
            found: &found,
            function: template.function,
            binding_function: template.function,
            bindings: HashMap::new(),
            values: HashMap::new(),
        })
    }

    /// Interpret one linked helper under its own lexical bindings.
    fn transformation_modifiers(&mut self, input: Transform<'_>) -> Option<normal::Modifiers> {
        let Transform {
            module,
            found,
            function,
            binding_function,
            bindings,
            values,
        } = input;
        let parsed = module.parsed;
        let tree = &parsed.tree;
        if !syntax::supported_transform_header(parsed, function) {
            return None;
        }
        self.inherited_work(parsed, function, &bindings)?;
        let (parameter, returned) = transformation_return(parsed, function)?;
        let mut modifiers = normal::Modifiers::default();
        let exports = normal::Exports::default();
        let structure = Structure::of(parsed, found);
        let mut normalizer = Normalizer::new(
            module.path,
            parsed,
            normal::Setting {
                dialect: self.setting.dialect,
                root: self.setting.root,
                exports: &exports,
                formatting: self.setting.formatting,
            },
            &structure,
        )
        .for_registration(binding_function, bindings);

        let chain = if tree.kind(returned) == "Identifier"
            && parsed.scopes.symbol_at(tree.span(returned).start) == Some(parameter)
        {
            "api:test".to_owned()
        } else {
            let condition = transform_condition(parsed, self.setting.dialect, returned, parameter)?;
            let truthy = self.condition_truth(parsed, condition.node, &values)?;
            modifiers.inert = truthy != condition.enabling;
            format!(
                "api:test.{}.({})",
                condition.name,
                normalizer.of(condition.node)
            )
        };
        self.charge(chain.len().saturating_mul(2))?;
        modifiers.untabled = chain.clone();
        modifiers.chain = chain;
        Some(modifiers)
    }

    fn condition_truth(
        &mut self,
        parsed: &Parsed,
        condition: NodeId,
        values: &HashMap<SymbolId, Value>,
    ) -> Option<bool> {
        let (value, spent) =
            normal::titles::value_within(parsed, condition, values, self.remaining_work())?;
        self.charge(spent)?;
        Some(match value {
            Value::Null => false,
            Value::Bool(value) => value,
            Value::Number(value) => value.as_f64()? != 0.0,
            Value::String(value) => !value.is_empty(),
            Value::Array(_) | Value::Object(_) => true,
        })
    }
}

fn wrapper_statement(tree: &lang::Tree, found: &Inventory, statement: NodeId) -> Option<NodeId> {
    let call = if tree.kind(statement) == "ExpressionStatement" {
        tree.inner(tree.child(statement, "expression")?)
    } else {
        tree.inner(statement)
    };
    let site = found.sites.iter().find(|site| site.node == call)?;
    matches!(site.kind, SiteKind::Wrapper(_)).then_some(call)
}
