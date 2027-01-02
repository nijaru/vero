//! A registrar owns a separate set of possibly admitted loans. Handle
//! liveness affects only observation, never the registrar's drain set.
use super::*;
use crate::mir::semantics::SpawnPlan;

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

#[derive(Clone, Debug)]
pub(crate) struct TaskInputs {
    pub registrar: Option<LocalId>,
    pub borrowed: BTreeSet<LocalId>,
}

impl Body {
    pub(super) fn spawned(&self, env: ValueId) -> &[mir::CaptureOperand] {
        let Some(InstKind::MakeEnvironment(id)) = self.definition(env) else {
            unreachable!("spawn requires a closure environment")
        };
        &self.semantics.environments[*id].captures
    }
}
impl Analyzer<'_> {
    pub(super) fn spawn(
        &self,
        state: &mut State,
        v: ValueId,
        registrar: ValueId,
        env: ValueId,
        validate: bool,
    ) -> Result<()> {
        let SpawnPlan {
            result_paths,
            returned,
            external_backing,
            span,
        } = &self.facts().spawns[&v];
        let captures = self.body.spawned(env);
        let admission = Admission {
            site: self.facts().expressions[&v],
            registrar: self.body.local(self.facts().accesses[&registrar].root),
        };
        // Retain unresolved earlier admissions at this site before assigning
        // the refusal proof to the new Result value.
        resolve(state, admission, true);
        for dep in state.values.get(&Slot::Value(env)).into_iter().flatten() {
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
                    admission,
                    loan: loan.clone(),
                    origin: dep.origin,
                    pending: true,
                });
            }
        }
        let mut deps = Dependencies::new();
        let payload = payload_path(VariantId::Ok);
        for mut dep in projected(state.values.get(&Slot::Value(registrar)), &[]) {
            // Owning/consuming the handle does not mutate the registrar.
            if let Some(loan) = &mut dep.loan {
                loan.lifetime_only = true;
            }
            dep.pointwise = false;
            dep.component.clone_from(&payload);
            deps.insert(dep);
        }
        for &index in returned {
            for original in state
                .values
                .get(&Slot::Value(captures[index].value))
                .into_iter()
                .flatten()
                .filter(|dep| dep.role == DependencyRole::Provenance)
            {
                for path in result_paths {
                    let mut dep = original.clone();
                    dep.role = DependencyRole::Provenance;
                    dep.pointwise = false;
                    dep.component.clone_from(&payload);
                    dep.component.push(Part::TaskResult);
                    dep.component.extend_from_slice(path);
                    deps.insert(dep);
                }
            }
        }
        deps.insert(Dependency {
            visit_guard: None,
            carrier: None,
            lent: None,
            origin: BackingOrigin::Known(Origin::Static),
            loan: None,
            component: vec![],
            role: DependencyRole::Admission(admission),
            via: None,
            pointwise: false,
        });
        state.values.insert(Slot::Value(v), deps);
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
            let escape = self.live.points[self.context][&node]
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
                .at(Span { file, start, end })
                .hint("Join the task inside its scope. For a void task, you can instead end the handled spawn with `;` inside the scope.");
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
