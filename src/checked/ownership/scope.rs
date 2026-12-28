//! A registrar owns a separate set of possibly admitted loans. Handle
//! liveness affects only observation, never the registrar's drain set.
use super::*;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct Admission {
    pub registrar: LocalId,
    site: ExprId,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct DrainLoan {
    pub admission: Admission,
    pub loan: Loan,
    pub origin: BackingOrigin,
    // Only the most recent instance of a spawn site can be discharged by
    // refining its Result. Prior instances (e.g. loop iterations) stay live.
    pending: bool,
}

#[derive(Clone)]
pub(in crate::checked) struct TaskInputs {
    pub registrar: Option<LocalId>,
    pub borrowed: BTreeSet<LocalId>,
}

#[derive(Clone, Debug)]
pub(super) struct Spawn {
    pub out: Slot,
    admission: Admission,
    registrar: Slot,
    environment: Slot,
    returned: Vec<Slot>,
    result_paths: Vec<Path>,
    // None means that this checked body owns the drain. Otherwise a borrow
    // must come from an input already protected through the actual drain.
    external_backing: Option<BTreeSet<LocalId>>,
    span: Span,
}

impl Spawn {
    pub(super) fn uses(&self) -> Vec<Slot> {
        let mut uses = vec![self.registrar, self.environment];
        uses.extend_from_slice(&self.returned);
        uses
    }
}

impl Builder<'_> {
    pub(super) fn scope_block(
        &mut self,
        id: ExprId,
        registrar: Option<LocalId>,
        deadline: &mut Option<Box<CheckedExpr>>,
        body: &mut CheckedBlock,
    ) {
        if let Some(deadline) = deadline {
            self.full_expression(|this| {
                this.expr(deadline);
                this.emit(Event::Use(vec![Slot::Expr(deadline.id)]));
            });
        }
        let cleanup = match registrar {
            Some(registrar) => {
                self.set(Slot::Local(registrar), vec![]);
                Cleanup::DrainScope(registrar)
            }
            None => Cleanup::EndCancelContext(id),
        };
        self.block_in(body, Some(Slot::Expr(id)), None, vec![cleanup]);
    }

    // The argument slot itself can die even when all the data it points
    // to survives. Record that dependency at formation, before a generic
    // helper can hide the adapter's representation behind its result.
    pub(super) fn adapter_frame(captures: &[Capture]) -> Option<Span> {
        let [source, callback] = captures else {
            unreachable!()
        };
        let borrowed = |access| matches!(access, Acquisition::Read | Acquisition::Mut);
        if borrowed(callback.formation)
            || matches!(callback.value.ty, Type::Callable(_))
            || matches!(&callback.value.ty, Type::Closure(c) if c.fields.iter().any(|(a, _)| borrowed(*a)))
        {
            return Some(callback.value.span);
        }
        // Mutable receivers always borrow the caller's place. Only a read
        // receiver can point at a by-value parameter slot in this frame.
        (source.formation == Acquisition::Read
            && !matches!(
                source.value.ty,
                Type::List(_)
                    | Type::Array { .. }
                    | Type::Struct(..)
                    | Type::Enum(..)
                    | Type::Deque(_)
            ))
        .then_some(source.value.span)
    }

    pub(super) fn prepare_environment(
        &mut self,
        out: Slot,
        captures: &mut [Capture],
        dependent: bool,
        frame: Option<Span>,
    ) {
        let mut prepared = Vec::new();
        for capture in captures.iter_mut() {
            let by_ref = matches!(capture.formation, Acquisition::Read | Acquisition::Mut);
            let borrower = by_ref.then_some(capture.value.id);
            self.acquire_with(
                &mut capture.value,
                capture.formation,
                borrower,
                &capture.accesses,
                false,
            );
            let argument = Slot::Expr(capture.value.id);
            for bound in &capture.requirements {
                self.emit(Event::Require {
                    argument,
                    allowed: vec![Transfer {
                        slot: argument,
                        component: vec![],
                        mode: TransferMode::WholeValue,
                        place: self.places.get(&capture.value.id).cloned(),
                        window: Some((None, None)),
                        coerced: false,
                    }],
                    bound: bound.clone(),
                    span: capture.value.span,
                    projection: false,
                });
            }
            prepared.push((argument, capture.formation, capture.value.span));
        }
        for capture in captures.iter() {
            self.capture_writeback(capture, captures);
        }
        // The visitor may publish an exit payload before its captures are
        // released. Resolve its checked sources against the acquired places,
        // not the union of all loans in the environment.
        for capture in captures.iter().filter(|c| !c.exit_sources.is_empty()) {
            let sources = capture
                .exit_sources
                .iter()
                .map(|source| {
                    let value = &captures[source.param].value;
                    Transfer {
                        slot: Slot::Expr(value.id),
                        component: source.component.clone(),
                        mode: source.mode.clone(),
                        place: self.places.get(&value.id).cloned(),
                        window: Some((None, None)),
                        coerced: false,
                    }
                })
                .collect();
            // This fresh slot starts as None. Its only possible payload is
            // the visitor result, so a general may-writeback would lose
            // precision by mixing the sources of unrelated tuple fields.
            let place = &self.places[&capture.value.id];
            debug_assert!(place.path.is_empty());
            self.emit(Event::VisitResult {
                out: Slot::Local(place.root),
                operation: capture.value.id,
                sources,
            });
        }
        self.emit(Event::Environment {
            out,
            captures: prepared,
            dependent,
            frame,
        });
    }

    pub(super) fn spawn(
        &mut self,
        out: Slot,
        registrar: &mut CheckedExpr,
        task: &mut CheckedExpr,
        direct: FnId,
    ) {
        self.acquire(registrar, Acquisition::Read, true);
        let registrar_local = registrar.place().expect("checked Scope place").root;
        let Slot::Expr(site) = out else {
            unreachable!()
        };
        let CheckedExprKind::Closure(captures) = &mut task.kind else {
            unreachable!()
        };
        let Type::Closure(shape) = &task.ty else {
            unreachable!()
        };
        let result_paths = carrier_paths(self.program, self.env(), &shape.signature.result);
        self.prepare_environment(Slot::Expr(task.id), captures, true, None);
        let local = self
            .cleanup
            .iter()
            .flatten()
            .any(|step| matches!(step, Cleanup::DrainScope(id) if *id == registrar_local));
        let external_backing = (!local).then(|| {
            let mut allowed = BTreeSet::from([registrar_local]);
            if let Some(inputs) = &self.task_inputs
                && inputs.registrar == Some(registrar_local)
            {
                allowed.extend(inputs.borrowed.iter().copied());
            }
            allowed
        });
        self.emit(Event::Spawn(Spawn {
            out,
            admission: Admission {
                registrar: registrar_local,
                site,
            },
            registrar: Slot::Expr(registrar.id),
            environment: Slot::Expr(task.id),
            returned: self.program.functions[direct.0]
                .from_sources
                .iter()
                .map(|s| Slot::Expr(captures[s.param].value.id))
                .collect(),
            result_paths,
            external_backing,
            span: task.span,
        }));
    }
}

impl Analyzer<'_> {
    pub(super) fn admit_task(
        &self,
        state: &mut State,
        spawn: &Spawn,
        validate: bool,
    ) -> Result<()> {
        let Spawn {
            out,
            admission,
            registrar,
            environment,
            returned,
            result_paths,
            external_backing,
            span,
        } = spawn;
        // Retain unresolved earlier admissions at this site before assigning
        // the refusal proof to the new Result value.
        resolve(state, *admission, true);
        for dep in state.values.get(environment).into_iter().flatten() {
            if validate && let Some(allowed) = external_backing {
                let survives = match dep.origin {
                    BackingOrigin::Known(Origin::Static) => true,
                    BackingOrigin::Known(Origin::Param(index)) => {
                        allowed.contains(&self.params[index].local)
                    }
                    _ => false,
                };
                if !survives {
                    let mut error = Diagnostic::invalid(
                        "V1005",
                        "task capture cannot be proven to survive this Scope registrar's drain",
                    )
                    .at(*span);
                    if let Some(related) = self.origin_related(dep.origin) {
                        error.related.push(related);
                    }
                    error.related.push((
                        self.locals[admission.registrar.0].span,
                        "Scope registrar is declared here".into(),
                    ));
                    return Err(error);
                }
            }
            if let Some(loan) = &dep.loan {
                state.tasks.insert(DrainLoan {
                    admission: *admission,
                    loan: loan.clone(),
                    origin: dep.origin,
                    pending: true,
                });
            }
        }
        let mut deps = Dependencies::new();
        let payload = payload_path(VariantId::Ok);
        for mut dep in projected(state.values.get(registrar), &[]) {
            // Owning/consuming the handle does not mutate the registrar.
            if let Some(loan) = &mut dep.loan {
                loan.lifetime_only = true;
            }
            dep.component.clone_from(&payload);
            deps.insert(dep);
        }
        for capture in returned {
            for original in state
                .values
                .get(capture)
                .into_iter()
                .flatten()
                .filter(|dep| dep.role == DependencyRole::Provenance)
            {
                for path in result_paths {
                    let mut dep = original.clone();
                    dep.role = DependencyRole::Provenance;
                    dep.component.clone_from(&payload);
                    dep.component.push(Part::TaskResult);
                    dep.component.extend_from_slice(path);
                    deps.insert(dep);
                }
            }
        }
        deps.insert(Dependency {
            carrier: None,
            lent: None,
            origin: BackingOrigin::Known(Origin::Static),
            loan: None,
            component: vec![],
            role: DependencyRole::Admission(*admission),
            via: None,
        });
        state.values.insert(*out, deps);
        Ok(())
    }

    pub(super) fn drain_scope(
        &self,
        node: Node,
        state: &mut State,
        registrar: LocalId,
        validate: bool,
    ) -> Result<()> {
        state
            .tasks
            .retain(|task| task.admission.registrar != registrar);
        if validate {
            let escape = self.live[node]
                .keys()
                .filter_map(|slot| state.values.get(slot))
                .flatten()
                .filter_map(|dep| dep.loan.as_ref())
                .find(|loan| loan.lifetime_only && loan.backing.root == registrar);
            if let Some(loan) = escape {
                let (file, start, end) = loan.span;
                let mut error = Diagnostic::invalid(
                    "V1005",
                    "TaskHandle cannot escape its Scope registrar's drain",
                )
                .at(Span { file, start, end });
                error.related.push((
                    self.locals[registrar.0].span,
                    "Scope registrar is declared here".into(),
                ));
                return Err(error);
            }
        }
        Ok(())
    }
}

pub(super) fn join_task(state: &mut State, out: Slot, handle: Slot) {
    let result = state
        .values
        .get(&handle)
        .into_iter()
        .flatten()
        .filter_map(|dep| {
            let (_, component) = dep.component.split_first()?;
            if dep.role != DependencyRole::Provenance || dep.component[0] != Part::TaskResult {
                return None;
            }
            let mut dep = dep.clone();
            dep.component = component.to_vec();
            Some(dep)
        })
        .collect();
    state.values.insert(out, result);
}

pub(super) fn refine_admission(
    state: &mut State,
    source: Slot,
    place: Option<&Footprint>,
    tag: VariantId,
    matches: bool,
) {
    let admitted = match tag {
        VariantId::Ok => matches,
        VariantId::Err => !matches,
        _ => return,
    };
    let tokens_at = |slot, path: &[Part]| {
        state
            .values
            .get(&slot)
            .into_iter()
            .flatten()
            .filter_map(move |dep| {
                if let DependencyRole::Admission(id) = dep.role
                    && dep.component == path
                {
                    Some(id)
                } else {
                    None
                }
            })
            .collect::<BTreeSet<_>>()
    };
    let mut tokens = tokens_at(source, &[]);
    if let Some(place) = place {
        tokens.extend(tokens_at(Slot::Local(place.root), &place.path));
    }
    for admission in tokens {
        resolve(state, admission, admitted);
    }
}

fn resolve(state: &mut State, admission: Admission, admitted: bool) {
    let mut confirmed = Vec::new();
    state.tasks.retain(|task| {
        if task.admission != admission || !task.pending {
            return true;
        }
        if admitted {
            confirmed.push(DrainLoan {
                pending: false,
                ..task.clone()
            });
        }
        false
    });
    state.tasks.extend(confirmed);
    for deps in state.values.values_mut() {
        deps.retain(|dep| dep.role != DependencyRole::Admission(admission));
    }
}

pub(super) fn invalidate_admissions(
    program: &CheckedProgram,
    values: &mut Dependencies,
    path: &[Part],
) {
    values.retain(|dep| !dep.role.is_token() || !paths_overlap(program, &dep.component, path));
}

// Repeatedly slicing a loop-carried descriptor can otherwise invent a new
// absolute offset on every back edge. At a given operation and carrier,
// retain the loan, split authority and backing path, but widen disagreeing
// coordinates. An unknown window absorbs all later concrete offsets.
fn widen_windows(deps: Dependencies) -> Dependencies {
    let mut windows = BTreeMap::new();
    let mut result = Dependencies::new();
    for dep in deps {
        let Some(loan) = &dep.loan else {
            result.insert(dep);
            continue;
        };
        let Some(index) = loan
            .backing
            .path
            .iter()
            .rposition(|part| !matches!(part, Part::Referent))
        else {
            result.insert(dep);
            continue;
        };
        let Part::SpanWindow { operation, .. } = loan.backing.path[index] else {
            result.insert(dep);
            continue;
        };
        let mut key = dep.clone();
        key.loan.as_mut().unwrap().backing.path[index] = Part::SpanWindow {
            operation,
            start: None,
            len: None,
        };
        // The input is a set: two distinct entries with the same key
        // necessarily disagree about the window.
        windows
            .entry(key)
            .and_modify(|prior| *prior = None)
            .or_insert(Some(dep));
    }
    result.extend(
        windows
            .into_iter()
            .map(|(wide, exact)| exact.unwrap_or(wide)),
    );
    result
}

// Loan sets are may facts (union). A Result proves a refusal only if it
// names the same admission on every incoming path (intersection).
pub(super) fn merge_values(
    prior: &mut BTreeMap<Slot, Dependencies>,
    mut incoming: BTreeMap<Slot, Dependencies>,
) -> bool {
    let mut changed = false;
    for (slot, deps) in prior.iter_mut() {
        let mut other = incoming.remove(slot).unwrap_or_default();
        let len = deps.len();
        // A refinement must be published on both branches. Within each
        // common component, union origins and step markers as usual.
        if deps.iter().chain(&other).any(|d| d.lent.is_some()) {
            // The slot and exact owner projection together identify the
            // provider, even for siblings implementing the same trait.
            let key = |d: &Dependency| {
                d.lent
                    .as_ref()
                    .map(|b| (d.component.clone(), b.path.clone()))
            };
            let keys = |ds: &Dependencies| ds.iter().filter_map(key).collect::<BTreeSet<_>>();
            let left = keys(deps);
            let right = keys(&other);
            deps.retain(|d| key(d).is_none_or(|k| right.contains(&k)));
            other.retain(|d| key(d).is_none_or(|k| left.contains(&k)));
        }
        deps.retain(|dep| !dep.role.is_token() || other.contains(dep));
        changed |= deps.len() != len;
        if other
            .iter()
            .any(|dep| !dep.role.is_token() && !deps.contains(dep))
        {
            let mut joined = deps.clone();
            joined.extend(other.into_iter().filter(|dep| !dep.role.is_token()));
            let joined = widen_windows(joined);
            changed |= *deps != joined;
            *deps = joined;
        }
    }
    for (slot, mut deps) in incoming {
        deps.retain(|dep| !dep.role.is_token());
        if !deps.is_empty() {
            prior.insert(slot, deps);
            changed = true;
        }
    }
    changed
}
