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
    let site = analyzer.expr(out).expect("GPU admission site");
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
        visit_guard: None,
        carrier: None,
        lent: None,
        origin: BackingOrigin::GpuScope(scope, span.file, span.start, span.end),
        loan: None,
        component: path.clone(),
        role: DependencyRole::Provenance,
        via: None,
        pointwise: false,
    });
    carried.insert(Dependency {
        visit_guard: None,
        origin: BackingOrigin::Known(Origin::Static),
        loan: None,
        component: path,
        carrier: None,
        lent: None,
        role: DependencyRole::GpuTicket(site),
        via: None,
        pointwise: false,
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

use crate::checked::gpu::{GpuOp, GpuType};
pub(crate) fn submission(target: &CallTarget) -> Option<GpuOp> {
    match target {
        CallTarget::Builtin(BuiltinOp::Gpu(GpuOp::Download)) => Some(GpuOp::Download),
        CallTarget::Builtin(BuiltinOp::GpuSubmit(id, _)) => Some(GpuOp::Submit(*id)),
        _ => None,
    }
}
pub(crate) fn protect(program: &CheckedProgram, op: GpuOp, arg: &CheckedArgument) -> bool {
    match op {
        GpuOp::Download => arg.parameter > 0,
        GpuOp::Submit(_) => matches!(
            program.gpu.kind(&arg.value.ty),
            Some(GpuType::Span | GpuType::MutSpan)
        ),
        _ => unreachable!(),
    }
}
