//! Hardware loans belong to the admission, not to the liveness of its ticket.
use super::*;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct JobLoan {
    pub site: ExprId,
    pub scope: usize,
    pub loan: Loan,
    // A subsequent admission at the same site cannot discharge a prior job.
    orphan: bool,
}

pub(super) fn admit(
    analyzer: &Analyzer<'_>,
    state: &mut State,
    out: Slot,
    scope: usize,
    inputs: &[Slot],
    span: Span,
    validate: bool,
) -> Result<()> {
    let Slot::Expr(site) = out else {
        unreachable!()
    };
    let old = std::mem::take(&mut state.gpu);
    state.gpu.extend(old.into_iter().map(|mut entry| {
        entry.orphan |= entry.site == site;
        entry
    }));
    discard_token(state, site);
    let mut carried = Dependencies::new();
    let path = payload_path(VariantId::Ok);
    for dep in inputs
        .iter()
        .flat_map(|input| state.values.get(input).into_iter().flatten())
    {
        if validate
            && matches!(
                dep.origin,
                BackingOrigin::Temporary(..)
                    | BackingOrigin::Projection(_)
                    | BackingOrigin::GpuScope(..)
            )
        {
            let mut error = Diagnostic::invalid(
                "V1005",
                "temporary GPU backing cannot survive through completion",
            )
            .at(span);
            if let Some(related) = analyzer.origin_related(dep.origin) {
                error.related.push(related);
            }
            return Err(error);
        }
        if let Some(loan) = &dep.loan {
            state.gpu.insert(JobLoan {
                site,
                scope,
                loan: loan.clone(),
                orphan: false,
            });
            // Retain provenance in the affine value so lexical destruction and
            // return checking still enforce that the ticket cannot outlive backing.
            let mut d = dep.clone();
            d.role = DependencyRole::Provenance;
            d.component.clone_from(&path);
            d.loan.as_mut().unwrap().lifetime_only = true;
            carried.insert(d);
        }
    }
    carried.insert(Dependency {
        carrier: None,
        lent: None,
        origin: BackingOrigin::GpuScope(scope, span.file, span.start, span.end),
        loan: None,
        component: path.clone(),
        role: DependencyRole::Provenance,
        via: None,
    });
    carried.insert(Dependency {
        origin: BackingOrigin::Known(Origin::Static),
        loan: None,
        component: path,
        carrier: None,
        lent: None,
        role: DependencyRole::GpuTicket(site),
        via: None,
    });
    state.values.insert(out, carried);
    Ok(())
}

pub(super) fn wait(state: &mut State, out: Slot, handle: Slot) {
    let sites = tokens(state, handle, &[]);
    for site in sites {
        release(state, site);
    }
    state.values.insert(out, Dependencies::new());
}

pub(super) fn refine(
    state: &mut State,
    source: Slot,
    place: Option<&Footprint>,
    tag: VariantId,
    matches: bool,
) {
    if !matches!(
        (tag, matches),
        (VariantId::Err, true) | (VariantId::Ok, false)
    ) {
        return;
    }
    let ok = payload_path(VariantId::Ok);
    let mut sites = tokens(state, source, &ok);
    if let Some(place) = place {
        let path = [place.path.as_slice(), &ok].concat();
        sites.extend(tokens(state, Slot::Local(place.root), &path));
    }
    for site in sites {
        release(state, site);
    }
}

fn tokens(state: &State, slot: Slot, path: &[Part]) -> BTreeSet<ExprId> {
    state
        .values
        .get(&slot)
        .into_iter()
        .flatten()
        .filter_map(|d| match d.role {
            DependencyRole::GpuTicket(site) if d.component == path => Some(site),
            _ => None,
        })
        .collect()
}

fn release(state: &mut State, site: ExprId) {
    state.gpu.retain(|loan| loan.site != site || loan.orphan);
    discard_token(state, site);
}

fn discard_token(state: &mut State, site: ExprId) {
    for deps in state.values.values_mut() {
        deps.retain(|dep| dep.role != DependencyRole::GpuTicket(site));
    }
}

impl Builder<'_> {
    pub(super) fn gpu_call(
        &mut self,
        out: Slot,
        op: crate::checked::gpu::GpuOp,
        args: &mut [CheckedArgument],
        span: Span,
    ) {
        use crate::checked::gpu::{GpuOp, GpuType};
        if op == GpuOp::Wait {
            let handle = &mut args[0].value;
            self.acquire(handle, Acquisition::Move, false);
            self.emit(Event::GpuWait {
                out,
                handle: Slot::Expr(handle.id),
            });
            return;
        }
        self.cleanup.push(Vec::new());
        let mut all = vec![];
        let mut inputs = vec![];
        for arg in args {
            let protect = match op {
                GpuOp::Download => arg.parameter > 0,
                GpuOp::Submit(_) => matches!(
                    self.program.gpu.kind(&arg.value.ty),
                    Some(GpuType::Span | GpuType::MutSpan)
                ),
                _ => unreachable!(),
            };
            self.acquire_argument(arg, protect, None);
            let slot = Slot::Expr(arg.value.id);
            if protect {
                inputs.push(slot);
            }
            all.push(slot);
            self.current_scope().push(Cleanup::Argument(arg.value.id));
        }
        self.cleanup.pop();
        self.emit(Event::Use(all));
        self.gpu_registrars.insert(*self.gpu_scopes.last().unwrap());
        self.emit(Event::GpuAdmit {
            out,
            scope: *self.gpu_scopes.last().unwrap(),
            inputs,
            span,
        });
    }
}
