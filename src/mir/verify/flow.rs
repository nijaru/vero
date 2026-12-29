//! Must-initialized registrars and possible live exit routes at each CFG join.
use super::*;
use crate::mir::{MirBuiltinOp, MirCallTarget, PendingRoute};

// The SSA result of BeginExit uniquely identifies its defining instruction.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum PendingLineageId {
    Fresh(ValueId),
    Carried(ValueId),
}

#[derive(Clone, Default, PartialEq, Eq)]
struct Flow {
    // Keep the defining instruction too: two branch-local initializations
    // do not constitute one dominating registration.
    initialized_gpu_slots: BTreeMap<LocalId, crate::mir::InstId>,
    outstanding_gpu_slots: BTreeSet<LocalId>,
    lineages: BTreeMap<ValueId, BTreeSet<PendingLineageId>>,
    // Key by wrapper origin so forwarding and block parameters preserve the
    // link. A join may supply several possible inner origins for one wrapper.
    nested_lineages: BTreeMap<PendingLineageId, BTreeSet<PendingLineageId>>,
    consumed_lineages: BTreeSet<PendingLineageId>,
    // A cleanup can suspend its own exit while an inner activation runs.
    active: Vec<BTreeSet<Option<ValueId>>>,
    routes: BTreeMap<ValueId, BTreeSet<u32>>,
}
impl Flow {
    fn join(&mut self, other: Self) -> bool {
        let old = self.clone();
        self.initialized_gpu_slots
            .retain(|s, id| other.initialized_gpu_slots.get(s) == Some(id));
        self.outstanding_gpu_slots
            .extend(other.outstanding_gpu_slots);
        self.consumed_lineages.extend(other.consumed_lineages);
        for (v, origins) in other.lineages {
            self.lineages.entry(v).or_default().extend(origins);
        }
        for (wrapper, origins) in other.nested_lineages {
            self.nested_lineages
                .entry(wrapper)
                .or_default()
                .extend(origins);
        }
        // Join from the top. A shorter stack represents a path with no
        // enclosing activation; never grow the stack on a CFG back-edge.
        for (depth, frame) in self.active.iter_mut().rev().enumerate() {
            if let Some(rhs) = other.active.iter().rev().nth(depth) {
                frame.extend(rhs);
            } else {
                frame.insert(None);
            }
        }
        for (v, rs) in other.routes {
            self.routes.entry(v).or_default().extend(rs);
        }
        *self != old
    }
    // Re-executing BeginExit must not reset aliases of its previous result.
    // Fold older generations together so the loop analysis stays finite.
    fn begin_lineage(&mut self, v: ValueId) -> PendingLineageId {
        let fresh = PendingLineageId::Fresh(v);
        let carried = PendingLineageId::Carried(v);
        if self.consumed_lineages.remove(&fresh) {
            self.consumed_lineages.insert(carried);
        }
        if let Some(inner) = self.nested_lineages.remove(&fresh) {
            self.nested_lineages
                .entry(carried)
                .or_default()
                .extend(inner);
        }
        for origins in self
            .lineages
            .values_mut()
            .chain(self.nested_lineages.values_mut())
        {
            if origins.remove(&fresh) {
                origins.insert(carried);
            }
        }
        fresh
    }
    fn current(&self, v: ValueId) -> bool {
        self.active
            .last()
            .is_some_and(|frame| frame.len() == 1 && frame.contains(&Some(v)))
    }
    fn origins(&self, v: ValueId) -> BTreeSet<PendingLineageId> {
        self.lineages.get(&v).cloned().unwrap_or_default()
    }
    fn define(&mut self, v: ValueId, routes: BTreeSet<u32>, origins: BTreeSet<PendingLineageId>) {
        *self.active.last_mut().unwrap() = BTreeSet::from([Some(v)]);
        self.lineages.insert(v, origins);
        self.routes.insert(v, routes);
    }
}

impl<E: MirTypeEnv, P: Phase> BodyVerifier<'_, E, P> {
    pub(super) fn verify_flow(&mut self, dom: &Dominators) {
        let b = self.body;
        let s = &b.semantics;
        let initial = Flow {
            active: vec![BTreeSet::from([None])],
            ..Flow::default()
        };
        // A shared caller may return to only the provider site that yielded
        // to it. Merging suspended sites here invents loop-carried aliases.
        let start = (b.entry, BTreeMap::new(), None);
        let mut entries = BTreeMap::from([(start.clone(), initial)]);
        let mut queue = VecDeque::from([start]);
        while let Some(key) = queue.pop_front() {
            let mut f = entries[&key].clone();
            let (bb, sites, _) = key;
            let blk = &b.blocks[bb];
            for i in &blk.instructions {
                match &i.kind {
                    InstKind::Effect(ObligationOp::InitGpuScope { slot }) => {
                        if f.outstanding_gpu_slots.contains(slot) {
                            self.err(
                                VerifyErrorKind::DrainViolation,
                                Some(bb),
                                "InitGpuScope would overwrite outstanding GPU admissions",
                            );
                        }
                        f.initialized_gpu_slots.insert(*slot, i.id);
                    }
                    InstKind::Call(id) => {
                        if let MirCallTarget::Builtin(
                            MirBuiltinOp::GpuDownload { registrar }
                            | MirBuiltinOp::GpuSubmit { registrar, .. },
                        ) = s.calls[*id].target
                        {
                            f.outstanding_gpu_slots.insert(registrar);
                            if !f.initialized_gpu_slots.contains_key(&registrar) {
                                self.err(
                                    VerifyErrorKind::DrainViolation,
                                    Some(bb),
                                    "readback registrar lacks dominating InitGpuScope",
                                );
                            }
                        }
                    }
                    InstKind::Effect(ObligationOp::DrainGpu { slot, pending }) => {
                        f.outstanding_gpu_slots.remove(slot);
                        if !f.initialized_gpu_slots.contains_key(slot) {
                            self.err(
                                VerifyErrorKind::DrainViolation,
                                Some(bb),
                                "DrainGpu without dominating InitGpuScope",
                            );
                        }
                        let valid = match pending {
                            Some(v) => f.current(*v),
                            None => f.active.last().unwrap().iter().flatten().all(|v| {
                                let MirTy::PendingExit(spec) = b.values[*v].ty else {
                                    return false;
                                };
                                f.routes.get(v).is_some_and(|rs| {
                                    rs.iter().all(|&r| {
                                        matches!(
                                            s.pending_specs[spec]
                                                .routes
                                                .get(r as usize)
                                                .map(|r| r.route),
                                            Some(PendingRoute::Normal)
                                        )
                                    })
                                })
                            }),
                        };
                        if !valid {
                            self.err(
                                VerifyErrorKind::DrainViolation,
                                Some(bb),
                                format!("missing or stale active pending exit at DrainGpu: expected {:?}, got {pending:?}", f.active),
                            );
                        }
                    }
                    InstKind::BeginExit {
                        route_index,
                        payload,
                        ..
                    } => {
                        if let Some(v) = i.result {
                            if !payload.is_some_and(|p| f.current(p)) {
                                f.active.push(BTreeSet::new());
                            }
                            let origin = f.begin_lineage(v);
                            if let Some(inner) = payload.and_then(|p| f.lineages.get(&p)) {
                                f.nested_lineages.insert(origin, inner.clone());
                            }
                            f.define(v, BTreeSet::from([*route_index]), BTreeSet::from([origin]));
                        }
                    }
                    InstKind::PrepareCrossing { pending, .. }
                    | InstKind::ForwardPending { pending, .. } => {
                        if !f.current(*pending) {
                            self.err(
                                VerifyErrorKind::PendingExitViolation,
                                Some(bb),
                                "stale pending transformation",
                            );
                        }
                        let mut routes = f.routes.get(pending).cloned().unwrap_or_default();
                        if let InstKind::ForwardPending { route_map, .. } = &i.kind {
                            let map: BTreeMap<_, _> = route_map.iter().copied().collect();
                            if !routes.iter().all(|r| map.contains_key(r)) {
                                self.err(
                                    VerifyErrorKind::PendingExitViolation,
                                    Some(bb),
                                    "ForwardPending misses live route",
                                );
                            }
                            routes = routes.iter().filter_map(|r| map.get(r).copied()).collect();
                        }
                        if let Some(v) = i.result {
                            f.define(v, routes, f.origins(*pending));
                        }
                    }
                    InstKind::ExtractPendingPayload {
                        pending,
                        spec,
                        route_index,
                    } => {
                        let origins = f.origins(*pending);
                        if !origins.is_disjoint(&f.consumed_lineages) {
                            self.err(
                                VerifyErrorKind::PendingExitViolation,
                                Some(bb),
                                "pending payload already consumed",
                            );
                        }
                        f.consumed_lineages.extend(&origins);
                        if !s.pending_specs[*spec].is_singleton()
                            && f.routes.get(pending) != Some(&BTreeSet::from([*route_index]))
                        {
                            self.err(
                                VerifyErrorKind::PendingExitViolation,
                                Some(bb),
                                "payload extraction on inactive route",
                            );
                        }
                        if let Some(v) = i.result
                            && let MirTy::PendingExit(id) = b.values[v].ty
                        {
                            if !f.current(*pending) {
                                f.active.push(BTreeSet::new());
                            }
                            let inner = origins
                                .iter()
                                .filter_map(|origin| f.nested_lineages.get(origin))
                                .flatten()
                                .copied()
                                .collect();
                            f.define(
                                v,
                                (0..s.pending_specs[id].routes.len() as u32).collect(),
                                inner,
                            );
                        } else if f.current(*pending) && f.active.len() > 1 {
                            f.active.pop();
                        }
                    }
                    _ => {}
                }
            }
            if matches!(
                blk.terminator,
                Terminator::Return(_) | Terminator::Complete { .. }
            ) && !f.outstanding_gpu_slots.is_empty()
            {
                self.err(
                    VerifyErrorKind::DrainViolation,
                    Some(bb),
                    "return with outstanding GPU admissions",
                );
            }
            let dispatch = if let Terminator::DispatchPending(id) = blk.terminator {
                Some(&s.dispatches[id])
            } else {
                None
            };
            if let Some(d) = dispatch
                && let Some(v) = d.pending
                && (!f.current(v)
                    || f.routes.get(&v).is_none_or(|routes| {
                        routes
                            .iter()
                            .any(|r| !d.arms.iter().any(|a| a.route_index == *r))
                    }))
            {
                self.err(
                    VerifyErrorKind::PendingExitViolation,
                    Some(bb),
                    "dispatch misses active pending route",
                );
            }
            if let Terminator::Resume(id) = blk.terminator
                && let Some(v) = s.resumes[id].pending
                && !f.current(v)
            {
                self.err(
                    VerifyErrorKind::PendingExitViolation,
                    Some(bb),
                    "resume with stale pending",
                );
            }
            for (index, edge) in blk.terminator.edges(s).into_iter().enumerate() {
                let mut next_sites = sites.clone();
                match blk.terminator {
                    Terminator::AccessorYield(id) => {
                        let y = &s.yields[id];
                        if s.opens[y.activation].needs_site_tag() {
                            next_sites.insert(y.activation, y.site_index);
                        }
                    }
                    Terminator::Resume(id) => {
                        let r = &s.resumes[id];
                        if next_sites
                            .remove(&r.activation)
                            .is_some_and(|site| site != r.targets[index].site_index)
                        {
                            continue;
                        }
                    }
                    _ => {}
                }
                let mut out = f.clone();
                // Generic provider boundaries produce a pending value rather
                // than forwarding an SSA argument from the predecessor.
                let implicit = match blk.terminator {
                    Terminator::Yield { .. } => Some(1),
                    Terminator::OpenAccessor(_) if !P::IS_SPECIALIZED && index == 1 => Some(0),
                    _ => None,
                };
                if let Some(route) = implicit
                    && let Some(&v) = b.blocks[edge.target].params.first()
                    && matches!(b.values[v].ty, MirTy::PendingExit(_))
                {
                    out.active.push(BTreeSet::new());
                    let origin = out.begin_lineage(v);
                    out.define(v, BTreeSet::from([route]), BTreeSet::from([origin]));
                }
                if let Some(d) = dispatch
                    && let Some(v) = d.pending
                {
                    let r = d.arms[index].route_index;
                    if !f.routes.get(&v).is_some_and(|rs| rs.contains(&r)) {
                        continue;
                    }
                    out.routes.insert(v, BTreeSet::from([r]));
                    if !edge.arguments.contains(&v) {
                        if out.active.len() > 1 {
                            out.active.pop();
                        } else {
                            out.active[0] = BTreeSet::from([None]);
                        }
                    }
                }
                for (&arg, &param) in edge.arguments.iter().zip(&b.blocks[edge.target].params) {
                    if matches!(b.values[param].ty, MirTy::PendingExit(_)) {
                        if !out.current(arg) {
                            self.err(
                                VerifyErrorKind::PendingExitViolation,
                                Some(bb),
                                "stale pending block argument",
                            );
                        }
                        out.define(
                            param,
                            out.routes.get(&arg).cloned().unwrap_or_default(),
                            out.origins(arg),
                        );
                    }
                }
                // A loop back-edge must not carry consumption of dead exits
                // into the next iteration. Keep any still-visible SSA alias.
                if dom.dominates(edge.target, bb) {
                    out.lineages.retain(|&v, _| match b.values[v].kind {
                        ValueKind::BlockParam { block, .. } => dom.dominates(block, edge.target),
                        ValueKind::Inst { block, .. } => {
                            block != edge.target && dom.dominates(block, edge.target)
                        }
                    });
                    // A live wrapper also keeps its carried aliases alive.
                    let mut live = BTreeSet::new();
                    let mut work: Vec<_> = out.lineages.values().flatten().copied().collect();
                    while let Some(id) = work.pop() {
                        if live.insert(id)
                            && let Some(inner) = out.nested_lineages.get(&id)
                        {
                            work.extend(inner);
                        }
                    }
                    out.nested_lineages.retain(|id, _| live.contains(id));
                    out.consumed_lineages.retain(|id| live.contains(id));
                }
                // At a join the miss path must not inherit ownership or
                // consumption of the hit path's nested payload (or vice versa).
                let route = out
                    .active
                    .last()
                    .and_then(|frame| frame.first())
                    .copied()
                    .flatten()
                    .and_then(|v| out.routes.get(&v).map(|rs| (v, rs.clone())));
                let next = (edge.target, next_sites, route);
                let changed = if let Some(entry) = entries.get_mut(&next) {
                    entry.join(out)
                } else {
                    entries.insert(next.clone(), out);
                    true
                };
                if changed {
                    queue.push_back(next)
                }
            }
        }
    }
}
