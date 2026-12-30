use super::*;

// A published operation describes a subset of retained origins, plus a
// possible borrow created only at invocation. Empty sets need a witness too:
// absence of a publication instead means the interface maximum.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct BoundFact {
    pub path: Key,
    pub step: bool,
}

// Dependency.component is the owning provider's exact place, not a leaf
// inside its representation. The operation is a checked declaration slot.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Key {
    pub operation: LendingOperation,
    pub path: Vec<String>,
}

impl Dependency {
    pub(super) fn publishes(&self, owner: &[Part], key: &Key) -> bool {
        self.component == owner && self.lent.as_ref().is_some_and(|fact| fact.path == *key)
    }
}

impl Key {
    pub fn bound(b: &LendingBound) -> Self {
        Self {
            operation: b.operation.expect("resolved publication"),
            path: b.path.clone(),
        }
    }
    pub fn source(s: &DependencySource) -> Self {
        Self {
            operation: s.resolved.expect("resolved projection"),
            path: s.operation.clone(),
        }
    }
    pub fn starts_with(&self, prefix: &Self) -> bool {
        self.operation == prefix.operation && self.path.starts_with(&prefix.path)
    }
    pub fn method(program: &CheckedProgram, id: FnId, component: &[Part]) -> Self {
        Self {
            operation: LendingOperation::function(program, id),
            path: key(&program.functions[id.0].name, component),
        }
    }
    pub fn call(program: &CheckedProgram, target: &CallTarget, component: &[Part]) -> Option<Self> {
        match target {
            CallTarget::Function(id, _)
                if program.functions[id.0]
                    .params
                    .first()
                    .is_some_and(|p| p.name == "self") =>
            {
                Some(Self::method(program, *id, component))
            }
            CallTarget::TraitMethod {
                trait_id,
                method_index,
                ..
            }
            | CallTarget::DynMethod {
                trait_id,
                method_index,
                ..
            } => Some(Self {
                operation: LendingOperation::Method(*trait_id, *method_index),
                path: key(
                    &program.traits[trait_id.0].methods[*method_index].name,
                    component,
                ),
            }),
            CallTarget::Callable { .. } => Some(Self {
                operation: LendingOperation::Invocation,
                path: key("call", component),
            }),
            _ => None,
        }
    }
}

pub(super) fn key(name: &str, component: &[Part]) -> Vec<String> {
    let mut path = vec![name.to_owned()];
    for part in component {
        if let Part::Variant(tag) = part {
            path.push(format!("{tag:?}"));
        }
    }
    path
}

pub(super) fn marker(path: Key, step: bool) -> Dependency {
    Dependency {
        visit_guard: None,
        origin: BackingOrigin::Known(Origin::Static),
        loan: None,
        component: vec![],
        role: DependencyRole::Provenance,
        via: None,
        carrier: None,
        lent: Some(BoundFact { path, step }),
    }
}

pub(super) fn seed(
    bounds: &[LendingBound],
    params: &[CheckedParam],
    param: &CheckedParam,
    state: &mut State,
) {
    for bound in bounds.iter().filter(|b| !b.growth) {
        let mut tagged = vec![marker(Key::bound(bound), false)];
        for source in &bound.sources {
            for d in state.values[&Slot::Local(params[source.param].local)]
                .iter()
                .filter(|d| d.lent.is_none() && starts_with(&d.component, &source.selector))
            {
                let mut d = d.clone();
                d.component.clear();
                d.lent = Some(BoundFact {
                    path: Key::bound(bound),
                    step: !source.inherited,
                });
                tagged.push(d);
            }
        }
        state
            .values
            .entry(Slot::Local(param.local))
            .or_default()
            .extend(tagged);
    }
}

pub(super) fn covers(source: &DependencySource, dep: &Dependency, local: LocalId) -> bool {
    source.operation.is_empty()
        || dep
            .loan
            .as_ref()
            .and_then(|l| l.projection.as_ref())
            .is_some_and(|(receiver, path)| {
                receiver.root == local
                    && receiver.path == source.selector
                    && path.starts_with(&Key::source(source))
            })
}

// A binding is itself an operation application, not just a receiver
// projection. Resolve every level against the same actual argument list.
fn substitution<'a>(
    program: &CheckedProgram,
    args: &'a [CheckedArgument],
    src: &DependencySource,
    add: &mut impl FnMut(&'a CheckedArgument, TransferMode),
) {
    let Some(arg) = args.iter().find(|a| a.parameter == src.param) else {
        return;
    };
    let Some(op) = src.operation.first() else {
        return add(arg, Contracts::mode_for_source(src));
    };
    let project = |fallback| TransferMode::Project(Key::source(src), Box::new(fallback));
    let step = || TransferMode::Step(Key::source(src));
    if let Some(fun) = src
        .resolved
        .and_then(|op| implementation(program, &arg.value.ty, op))
    {
        for input in &fun.from_sources {
            let path = key(op, &input.component);
            if !(path.starts_with(&src.operation) || src.operation.starts_with(&path)) {
                continue;
            }
            if input.param == 0 {
                add(
                    arg,
                    project(if input.inherited {
                        Contracts::mode_for_source(input)
                    } else {
                        step()
                    }),
                );
            } else {
                let binding = src
                    .bindings
                    .iter()
                    .find(|b| b.param_index == input.param)
                    .expect("every operation input has a checked substitution");
                for term in &binding.terms {
                    substitution(program, args, term, add);
                }
            }
        }
    } else {
        add(arg, project(step()));
        for term in src.bindings.iter().flat_map(|b| &b.terms) {
            substitution(program, args, term, add);
        }
    }
}

// Specialize only the operation's checked interface. A generic argument
// may now have a unique concrete implementation of the resolved trait slot.
fn implementation<'a>(
    program: &'a CheckedProgram,
    ty: &Type,
    operation: LendingOperation,
) -> Option<&'a CheckedFunction> {
    let id = match operation {
        LendingOperation::Function(id) => id,
        LendingOperation::Invocation => return None,
        LendingOperation::Method(tr, slot) => {
            let Type::Struct(owner, _) = ty else {
                return None;
            };
            let name = &program.traits[tr.0].methods[slot].name;
            let mut matches = program.impls_for_trait(tr).iter().filter_map(|id| {
                let imp = &program.impls[id.0];
                if !matches!(imp.target_ty,Type::Struct(id,_) if id==*owner) {
                    return None;
                }
                imp.methods
                    .iter()
                    .find(|(n, _)| n == name)
                    .map(|(_, id)| *id)
            });
            let first = matches.next()?;
            if matches.next().is_some() {
                return None;
            }
            first
        }
    };
    Some(&program.functions[id.0])
}

// A result forwarded from an input is conditional on the receiver's
// operation actually selecting that input. Keep that proof on the loan.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Application {
    pub receiver: Footprint,
    pub operation: Key,
    pub input: usize,
}

pub(super) fn call_bounds<'b>(
    program: &'b CheckedProgram,
    target: &'b CallTarget,
    input: Option<usize>,
) -> &'b [LendingBound] {
    let contract = match target {
        CallTarget::Function(id, _) => &program.functions[id.0].lending,
        CallTarget::TraitMethod {
            trait_id,
            method_index,
            ..
        }
        | CallTarget::DynMethod {
            trait_id,
            method_index,
            ..
        } => &program.traits[trait_id.0].methods[*method_index].lending,
        CallTarget::Callable { signature, .. } => &signature.effects.lending,
        _ => return &[],
    };
    contract.bounds(input)
}

impl Analyzer<'_> {
    // A directly forwarded capture can require its own inherited publication.
    // Discharge that precondition on the acquired environment value, before
    // the closure escapes. Do not infer cross-argument or selected bounds.
    pub(super) fn capture_requirements(
        &self,
        params: &[CheckedParam],
        states: &States,
    ) -> BTreeMap<LocalId, Vec<LendingBound>> {
        let mut required = BTreeMap::<_, Vec<_>>::new();
        for (&node, state) in states {
            let Some(op) = self.body.operation(node) else {
                continue;
            };
            for sem::Requirement {
                argument: id,
                allowed,
                bound,
                ..
            } in &op.requirements
            {
                let [source] = allowed.as_slice() else {
                    continue;
                };
                if source.source != sem::Source::Value(*id)
                    || !matches!(source.mode, TransferMode::WholeValue)
                {
                    continue;
                }
                let Some(place) = self.facts().accesses.get(id).filter(|g| g.base_len == 0) else {
                    continue;
                };
                let root = state
                    .receivers
                    .get(&Slot::Value(*id))
                    .copied()
                    .unwrap_or(self.body.local(place.root));
                let Some(index) = self
                    .captures
                    .params
                    .clone()
                    .find(|&i| params[i].local == root)
                else {
                    continue;
                };
                let mut requirement = bound.clone();
                requirement.sources = vec![DependencySource::inherited(index, vec![])];
                required.entry(root).or_default().push(requirement);
            }
        }
        required
    }
}

impl Contracts<'_> {
    pub(super) fn record_application(
        &self,
        target: &CallTarget,
        args: &[CheckedArgument],
        arg: &CheckedArgument,
        transfer: &mut Transfer,
    ) {
        let Some(operation) = Key::call(self.program, target, &transfer.component) else {
            return;
        };
        let receiver = match target {
            CallTarget::Callable { callee, .. } => {
                let Type::Param(i) = callee.ty else { return };
                let Some((names, _)) = &self.generics.params[i].callable else {
                    return;
                };
                if arg.parameter >= names.len() {
                    return;
                }
                callee.as_ref()
            }
            _ if arg.parameter != 0 => {
                let Some(receiver) = args.iter().find(|a| a.parameter == 0) else {
                    return;
                };
                &receiver.value
            }
            _ => return,
        };
        let Some(place) = self.place(receiver) else {
            return;
        };
        let app = Application {
            receiver: place.clone(),
            operation,
            input: arg.parameter,
        };
        transfer.mode = TransferMode::Apply(app, Box::new(transfer.mode.clone()));
    }
    pub(super) fn publications(
        &self,
        args: &[CheckedArgument],
        bounds: &[LendingBound],
        growth: bool,
    ) -> Vec<Transfer> {
        let mut result = Vec::new();
        for bound in bounds.iter().filter(|b| b.growth == growth) {
            let mut add = |arg: &CheckedArgument, mode| {
                result.push(Transfer {
                    slot: Operand::Expr(arg.value.id),
                    component: vec![],
                    mode: TransferMode::Publish(Key::bound(bound), Box::new(mode)),
                    place: self.place(&arg.value),
                    window: Some((None, None)),
                    coerced: false,
                })
            };
            if let Some(arg) = args.first() {
                add(arg, TransferMode::Empty);
            }
            for src in &bound.sources {
                substitution(self.program, args, src, &mut add);
            }
        }
        result
    }
}
