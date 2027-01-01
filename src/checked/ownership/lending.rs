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

pub(super) fn application_depth(program: &CheckedProgram, from: &[DependencySource]) -> usize {
    program
        .provider_invariants
        .iter()
        .map(|i| i.depth)
        .fold(depth(from), usize::max)
}

pub(super) fn depth(sources: &[DependencySource]) -> usize {
    sources
        .iter()
        .flat_map(|s| &s.bindings)
        .map(|input| 1 + depth(&input.terms))
        .max()
        .unwrap_or(0)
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

// Results borrow the receiver now. A publication instead carries a marker
// for the address that a later step will acquire on its own receiver.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Use {
    Result,
    Publication,
}

impl<'p> Contracts<'p> {
    // Direct calls know the trait arguments. A projected operation records
    // only the trait slot, so never pick between possible implementations.
    pub(super) fn method_override(
        &self,
        receiver: &Type,
        tr: TraitId,
        slot: usize,
        args: Option<&[Type]>,
    ) -> Option<&'p CheckedFunction> {
        if matches!(
            receiver,
            Type::Param(_) | Type::Opaque(..) | Type::AssocProj { .. } | Type::Dyn(_)
        ) {
            return None;
        }
        let trait_def = &self.program.traits[tr.0];
        let imp = if args.is_some() || trait_def.generics.params.is_empty() {
            let (id, _) = types::find_matching_impl(
                self.program,
                self.generics,
                tr,
                receiver,
                args.unwrap_or_default(),
            )?;
            &self.program.impls[id.0]
        } else {
            // Without trait arguments only a unique nominal implementation
            // can refine the slot. Count inherited defaults as candidates.
            if !matches!(receiver, Type::Struct(..) | Type::Enum(..)) {
                return None;
            }
            let mut candidates = self
                .program
                .impls_for_trait(tr)
                .iter()
                .map(|id| &self.program.impls[id.0])
                .filter(|imp| match (&imp.target_ty, receiver) {
                    (Type::Struct(a, _), Type::Struct(b, _)) => a == b,
                    (Type::Enum(a, _), Type::Enum(b, _)) => a == b,
                    (Type::Param(_), _) => true,
                    _ => false,
                });
            let first = candidates.next()?;
            if candidates.next().is_some() {
                return None;
            }
            first
        };
        let name = &trait_def.methods[slot].name;
        let (_, id) = imp.methods.iter().find(|(n, _)| n == name)?;
        Some(&self.program.functions[id.0])
    }

    pub(super) fn substitute<'a>(
        &self,
        args: &'a [CheckedArgument],
        src: &DependencySource,
        usage: Use,
        add: &mut dyn FnMut(&'a CheckedArgument, TransferMode),
    ) {
        let Some(arg) = args.iter().find(|a| a.parameter == src.param) else {
            return;
        };
        let Some(op) = src.operation.first() else {
            return add(arg, Self::mode_for_source(src));
        };
        let operation = Key::source(src);
        let project = |fallback| TransferMode::Project(operation.clone(), Box::new(fallback));
        let receiver = || match usage {
            Use::Result => TransferMode::Whole,
            Use::Publication => TransferMode::Step(operation.clone()),
        };
        // An unknown implementation may use the receiver and every input.
        // A checked, concrete interface can eliminate unused alternatives.
        let implementation = src
            .resolved
            .and_then(|op| match op {
                LendingOperation::Function(id) => Some(&self.program.functions[id.0]),
                LendingOperation::Invocation => None,
                LendingOperation::Method(tr, slot) => {
                    self.method_override(&arg.value.ty, tr, slot, None)
                }
            })
            .filter(|fun| fun.from_sources.iter().all(|s| s.bindings.is_empty()));
        let selects = |input: &&DependencySource| {
            let path = key(op, &input.component);
            path.starts_with(&src.operation) || src.operation.starts_with(&path)
        };
        if let Some(fun) = implementation {
            for input in fun
                .from_sources
                .iter()
                .filter(selects)
                .filter(|s| s.param == 0)
            {
                add(
                    arg,
                    project(if input.inherited {
                        Self::mode_for_source(input)
                    } else {
                        receiver()
                    }),
                );
            }
        } else {
            add(arg, project(receiver()));
        }
        for binding in &src.bindings {
            if implementation.is_some_and(|fun| {
                !fun.from_sources
                    .iter()
                    .filter(selects)
                    .any(|s| s.param == binding.param_index)
            }) {
                continue;
            }
            for term in &binding.terms {
                self.substitute(args, term, usage, &mut |input, mut mode| {
                    if usage == Use::Result
                        && let Some(place) = self.place(&arg.value)
                    {
                        mode = TransferMode::Apply(
                            Application {
                                receiver: place,
                                operation: operation.clone(),
                                input: binding.param_index,
                            },
                            Box::new(mode),
                        );
                    }
                    add(input, mode);
                });
            }
        }
    }
}

// A result forwarded from an input is conditional on the receiver's
// operation actually selecting that input. Keep that proof on the loan.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Application {
    pub receiver: Footprint,
    pub operation: Key,
    pub input: usize,
}

impl Application {
    pub(super) fn inputs<'a>(
        &self,
        term: &'a DependencySource,
    ) -> impl Iterator<Item = &'a DependencySource> {
        term.bindings
            .iter()
            .filter(move |b| {
                b.param_index == self.input && self.operation.starts_with(&Key::source(term))
            })
            .flat_map(|b| &b.terms)
    }
}

pub(super) fn input_bounds<'b>(
    program: &'b CheckedProgram,
    target: &'b CallTarget,
    input: usize,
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
    contract.bounds(Some(input))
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
                self.substitute(args, src, Use::Publication, &mut add);
            }
        }
        result
    }
}
