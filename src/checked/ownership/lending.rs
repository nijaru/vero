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
            operation: b.operation.clone().expect("resolved publication"),
            path: b.path.clone(),
        }
    }
    pub fn source(s: &DependencySource) -> Self {
        Self {
            operation: s.resolved.clone().expect("resolved projection"),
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
            CallTarget::Function(id, args)
                if program.functions[id.0]
                    .params
                    .first()
                    .is_some_and(|p| p.name == "self") =>
            {
                let mut key = Self::method(program, *id, component);
                key.operation.map_types(&mut |ty| ty.substitute(args));
                Some(key)
            }
            CallTarget::TraitMethod {
                trait_id,
                trait_args,
                method_index,
                ..
            }
            | CallTarget::DynMethod {
                trait_id,
                trait_args,
                method_index,
                ..
            } => Some(Self {
                operation: LendingOperation::Method(
                    TraitRef {
                        trait_id: *trait_id,
                        args: trait_args.clone(),
                    },
                    *method_index,
                ),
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
        pointwise: false,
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
                    step: !source.kind.inherited(),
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
    // Both direct and projected calls use the exact checked trait reference.
    // Never look through an abstract receiver or inspect a default's body.
    pub(super) fn method_override(
        &self,
        receiver: &Type,
        tr: TraitId,
        slot: usize,
        args: &[Type],
    ) -> Option<(&'p CheckedFunction, Vec<Type>)> {
        if matches!(
            receiver,
            Type::Param(_) | Type::Opaque(..) | Type::AssocProj { .. } | Type::Dyn(_)
        ) {
            return None;
        }
        let (id, subst) =
            types::find_matching_impl(self.program, self.generics, tr, receiver, args)?;
        let imp = &self.program.impls[id.0];
        let name = &self.program.traits[tr.0].methods[slot].name;
        let (_, id) = imp.methods.iter().find(|(n, _)| n == name)?;
        Some((&self.program.functions[id.0], subst))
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
        // An inherited or abstract method still has the trait's maximum.
        // A nested application needs its own proof; keep all inputs if the
        // selected header itself projects another call with bindings.
        let sources = match &operation.operation {
            LendingOperation::Function(id) => Some(&self.program.functions[id.0].from_sources),
            LendingOperation::Invocation => None,
            LendingOperation::Method(tr, slot) => {
                let declared = &self.program.traits[tr.trait_id.0].methods[*slot];
                Some(
                    self.method_override(&arg.value.ty, tr.trait_id, *slot, &tr.args)
                        .map_or(&declared.from_sources, |(f, _)| &f.from_sources),
                )
            }
        }
        .filter(|sources| sources.iter().all(|s| s.bindings.is_empty()));
        let selects = |input: &&DependencySource| {
            let path = key(op, &input.component);
            path.starts_with(&src.operation) || src.operation.starts_with(&path)
        };
        if let Some(sources) = sources {
            for input in sources.iter().filter(selects).filter(|s| s.param == 0) {
                add(
                    arg,
                    project(if input.kind.inherited() {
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
            if sources.is_some_and(|sources| {
                !sources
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
