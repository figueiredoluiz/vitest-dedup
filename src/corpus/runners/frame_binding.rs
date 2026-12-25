//! Binding ordinary runner arguments in their lexical invocation frame.

use super::*;

pub(super) struct CallRequest<'a> {
    pub module: Module<'a>,
    pub call: NodeId,
    pub parent: Option<&'a Frame>,
    pub depth: usize,
}

pub(super) struct FrameRequest<'a> {
    pub function: NodeId,
    pub parameters: &'a [inventory::runners::Parameter],
    pub actual: &'a [Value],
    pub parent: Option<&'a Frame>,
}

struct LinkedCall<'a> {
    owner: Module<'a>,
    import: NodeId,
    imported: &'a Imported,
    actual: Vec<Value>,
    depth: usize,
}

struct ParameterInput<'a> {
    selected: &'a inventory::runners::ParameterBinding,
    actual: Option<&'a Value>,
}

impl Planner<'_> {
    /// Resolve and bind a call, then interpret it under the appropriate parent frame.
    pub(super) fn call(&mut self, input: CallRequest<'_>, run: &mut Run) -> Option<Invocation> {
        let CallRequest {
            module,
            call,
            parent,
            depth,
        } = input;
        if depth == 0 {
            return None;
        }
        let parsed = module.parsed;
        let (callee, symbol) = identifier_callee(parsed, call)?;
        let binding = parsed.scopes.symbol(symbol);
        self.prove_unwritten(parsed, symbol)?;
        let empty = HashMap::new();
        let values = parent.map_or(&empty, |frame| &frame.values);
        let actual = self.arguments(module, call, values)?;
        if let Declaration::Import {
            import, imported, ..
        } = &binding.declaration
        {
            return self.call_imported(
                LinkedCall {
                    owner: module,
                    import: *import,
                    imported,
                    actual,
                    depth,
                },
                run,
            );
        }
        let found = self.invocation_inventory(module, parent, run)?;
        let plan = inventory::runners::local(parsed, &found, callee).ok()?;
        self.execute(
            Execution {
                module,
                function: plan.function,
                parameters: &plan.parameters,
                steps: &plan.steps,
                actual,
                parent,
                depth: depth - 1,
            },
            run,
        )
    }

    fn call_imported(&mut self, input: LinkedCall<'_>, run: &mut Run) -> Option<Invocation> {
        let LinkedCall {
            owner,
            import,
            imported,
            actual,
            depth,
        } = input;
        let name = match imported {
            Imported::Named(name) => name.as_str(),
            Imported::Default => "default",
            Imported::Namespace => return None,
        };
        let helper = self.imported_source(owner, import, run)?;
        let template = self.runner_template(helper, name, run)?;
        let depth = depth.checked_sub(template.resolution_depth)?;
        self.admit_dependencies(&template.dependency_bytes, &template.dependencies, run)?;
        self.execute(
            Execution {
                module: Module {
                    path: &template.path,
                    source: &template.source,
                    parsed: &template.parsed,
                },
                function: template.function,
                parameters: &template.parameters,
                steps: &template.steps,
                actual,
                parent: None,
                depth,
            },
            run,
        )
    }

    /// Construct a bound invocation, extending an enclosing factory frame where applicable.
    pub(super) fn frame(&mut self, module: Module<'_>, input: FrameRequest<'_>) -> Option<Frame> {
        let FrameRequest {
            function,
            parameters,
            actual,
            parent,
        } = input;
        let parsed = module.parsed;
        if let Some(parent) = parent {
            self.derived_copy_work(&parent.derived)?;
            self.inherited_work(parsed, function, &parent.bindings)?;
        }
        let mut frame = Frame {
            diagnostic_only: false,
            mutation_sites: self
                .mutation_sites
                .get(module.path)
                .cloned()
                .unwrap_or_default(),
            inventory: None,
            function,
            bindings: parent.map_or_else(HashMap::new, |frame| frame.bindings.clone()),
            values: parent.map_or_else(HashMap::new, |frame| frame.values.clone()),
            sites: HashSet::new(),
            registrations: HashSet::new(),
            inert_statements: if std::ptr::eq(parsed, self.caller) {
                self.inert_statements.clone()
            } else {
                None
            },
            derived: parent.map_or_else(HashMap::new, |frame| frame.derived.clone()),
        };
        for (index, parameter) in parameters.iter().enumerate() {
            for selected in &parameter.bindings {
                self.bind_parameter(
                    parsed,
                    ParameterInput {
                        selected,
                        actual: actual.get(index),
                    },
                    &mut frame,
                )?;
            }
        }
        Some(frame)
    }

    fn bind_parameter(
        &mut self,
        parsed: &Parsed,
        input: ParameterInput<'_>,
        frame: &mut Frame,
    ) -> Option<()> {
        let selected = input.selected;
        let tree = &parsed.tree;
        let used = !parsed.scopes.symbol(selected.symbol).references.is_empty();
        if input.actual.is_none() && selected.path.is_empty() && selected.default.is_none() {
            return (!used).then_some(());
        }
        let value = self.parameter_value(parsed, input, frame)?;
        if !used {
            return Some(());
        }
        let binding = normal::InvocationValue::scalar(&value)?;
        self.charge(
            binding
                .form
                .len()
                .saturating_add(binding.shape.len())
                .saturating_mul(tree.nodes().count()),
        )?;
        frame.bindings.insert(selected.symbol, binding);
        frame.values.insert(selected.symbol, value);
        Some(())
    }

    fn parameter_value(
        &mut self,
        parsed: &Parsed,
        input: ParameterInput<'_>,
        frame: &Frame,
    ) -> Option<Value> {
        if let Some(value) = own_parameter_value(&input)? {
            return Some(value.clone());
        }
        let (value, spent) = normal::titles::value_within(
            parsed,
            input.selected.default?,
            &frame.values,
            self.remaining_work(),
        )?;
        self.charge(spent)?;
        Some(value)
    }
}

fn own_parameter_value<'a>(input: &ParameterInput<'a>) -> Option<Option<&'a Value>> {
    let mut value = input.actual;
    for key in &input.selected.path {
        let object = value?.as_object()?;
        if !object.contains_key(key) && inherited_object_property(key) {
            return None;
        }
        value = object.get(key);
    }
    Some(value)
}

/// Own-property absence still reads these inherited values from an ordinary object literal.
fn inherited_object_property(name: &str) -> bool {
    matches!(
        name,
        "constructor"
            | "__defineGetter__"
            | "__defineSetter__"
            | "hasOwnProperty"
            | "__lookupGetter__"
            | "__lookupSetter__"
            | "isPrototypeOf"
            | "propertyIsEnumerable"
            | "toString"
            | "valueOf"
            | "__proto__"
            | "toLocaleString"
    )
}
