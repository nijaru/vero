//! MIR points are before instruction i, or before the terminator at len().
use super::*;
use analysis::{Demand, Live};
use mir::Idx;
use mir::{Inst, ObligationOp as Op, StoreTarget};
use std::collections::VecDeque;

impl sem::Assignment {
    pub(super) fn observes_root(&self) -> bool {
        self.requires_live
            || self.alias
            || !self.deref_projections.is_empty()
            || self.path.iter().any(|p| !matches!(p, Part::Field(_)))
    }
}

impl Body {
    pub(super) fn facts(&self) -> &sem::Ownership {
        self.semantics
            .ownership
            .as_deref()
            .expect("generic ownership")
    }
    pub(super) fn local(&self, id: mir::LocalId) -> LocalId {
        self.locals[id].checked_local.expect("checked storage")
    }
    pub(super) fn inst(&self, (bb, i): Node) -> Option<&Inst> {
        self.blocks[bb].instructions.get(i)
    }
    pub(super) fn end(&self, bb: BlockId) -> Node {
        (bb, self.blocks[bb].instructions.len())
    }
    pub(super) fn operations(&self) -> impl Iterator<Item = &sem::Operation> {
        let f = self.facts();
        f.calls
            .values()
            .chain(f.projections.values())
            .chain(f.environments.values().map(|e| &e.captures))
    }
    pub(super) fn operation(&self, node: Node) -> Option<&sem::Operation> {
        let f = self.facts();
        match self.inst(node).map(|i| &i.kind) {
            Some(InstKind::Call(id)) => f.calls.get(id),
            Some(InstKind::MakeEnvironment(id)) => Some(&f.environments.get(id)?.captures),
            None => match self.blocks[node.0].terminator {
                Terminator::OpenAccessor(id) => f.projections.get(&id),
                _ => None,
            },
            _ => None,
        }
    }
    fn source(&self, t: &sem::Transfer) -> Slot {
        match t.source {
            sem::Source::Value(v) => Slot::Value(v),
            sem::Source::Local(l) => Slot::Local(self.local(l)),
        }
    }
    fn storage(&self, l: mir::LocalId) -> Slot {
        self.locals[l]
            .checked_local
            .map_or(Slot::Spill(l), Slot::Local)
    }
    pub(super) fn defined_slot(&self, inst: &Inst) -> Option<Slot> {
        match inst.kind {
            InstKind::Store(id) => {
                if let Some(a) = self.facts().stores.get(&inst.id) {
                    return (!a.alias && a.path.is_empty() && a.replaced.is_none())
                        .then(|| Slot::Local(self.local(a.root)));
                }
                let StoreTarget::Place(p) = self.semantics.stores[id].target else {
                    return None;
                };
                let local = &self.locals[self.places[p].root];
                // A borrowed pattern's physical pointer store follows BindAlias.
                if local.borrowed {
                    return None;
                }
                Some(self.storage(self.places[p].root))
            }
            InstKind::Effect(
                Op::BindAlias { local, .. }
                | Op::BindProjection { binding: local, .. }
                | Op::StorageDead { local }
                | Op::EndProjection { binding: local, .. }
                | Op::EnterScope {
                    registrar: local, ..
                },
            ) => self.locals[local].checked_local.map(Slot::Local),
            _ => inst.result.map(Slot::Value),
        }
    }
    fn group_demand<'a>(&'a self, g: &'a sem::AccessGroup, live: &mut Live<'a>) {
        for a in &g.accesses {
            a.add_demand(self.local(g.root), live);
        }
    }
    fn write_uses(&self, w: &sem::Writeback, live: &mut Live<'_>) {
        live.insert(Slot::Value(w.argument), Demand::Whole);
        if let Some((l, _)) = &w.place {
            live.insert(Slot::Local(self.local(*l)), Demand::Whole);
        }
        for t in &w.incoming {
            live.insert(self.source(t), Demand::Whole);
        }
    }
    fn uses<'a>(&'a self, node: Node, live: &mut Live<'a>, pinned: &BTreeSet<ValueId>) {
        let f = self.facts();
        let bb = node.0;
        let values = if let Some(inst) = self.inst(node) {
            if let Some(def) = self.defined_slot(inst) {
                live.remove(&def);
            }
            if let Some(v) = inst.result {
                if pinned.contains(&v) {
                    live.insert(Slot::Pin(v), Demand::Whole);
                }
                if let Some(g) = f.accesses.get(&v) {
                    self.group_demand(g, live);
                }
                if let Some(flow) = f.flows.get(&v) {
                    for (_, src, _) in &flow.inputs {
                        live.insert(Slot::Value(*src), Demand::Whole);
                    }
                }
                if let Some(src) = f.indices.get(&v).and_then(|r| r.source) {
                    live.insert(Slot::Value(src), Demand::Whole);
                }
                if let InstKind::Spawn { task_env, .. } = inst.kind {
                    let captures = self.spawned(task_env);
                    for &i in &f.spawns[&v].returned {
                        live.insert(Slot::Value(captures[i].value), Demand::Whole);
                    }
                }
            }
            if let Some(a) = f.stores.get(&inst.id) {
                live.insert(Slot::Value(a.value), Demand::Whole);
                let slot = Slot::Local(self.local(a.root));
                if a.observes_root() {
                    live.insert(slot, Demand::Whole);
                } else if !a.path.is_empty()
                    && let Some(demand) = live.get_mut(&slot)
                {
                    demand.kill(&a.path);
                    if matches!(demand, Demand::Fields(paths) if paths.is_empty()) {
                        live.remove(&slot);
                    }
                }
            }
            if let Some(&l) = f.drop_uses.get(&inst.id) {
                live.insert(self.storage(l), Demand::Whole);
            }
            match inst.kind {
                InstKind::Effect(Op::BindProjection {
                    collection: Some((place, _)),
                    ..
                }) => {
                    live.insert(
                        Slot::Local(self.local(self.places[place].root)),
                        Demand::Whole,
                    );
                }
                InstKind::Effect(Op::EndProjection { activation, .. }) => {
                    if let Some(op) = f.projections.get(&activation) {
                        for w in &op.release_writebacks {
                            self.write_uses(w, live);
                        }
                    }
                }
                _ => (),
            }
            // EndStep names the expired borrow; it doesn't observe its value.
            if matches!(inst.kind, InstKind::Effect(Op::EndStep { .. })) {
                vec![]
            } else {
                mir::verify::inst_uses(self, &inst.kind)
            }
        } else {
            let term = &self.blocks[bb].terminator;
            if let Some((_, Some(payload), _)) = f.exits.get(&bb) {
                live.insert(Slot::Value(*payload), Demand::Whole);
            }
            if matches!(term, Terminator::Return(_) | Terminator::Complete { .. }) {
                for &l in &f.writeback_outputs {
                    live.insert(Slot::Local(self.local(l)), Demand::Whole);
                }
            }
            mir::verify::term_uses(self, term)
        };
        live.extend(values.into_iter().map(|v| (Slot::Value(v), Demand::Whole)));
        if let Some(op) = self.operation(node) {
            for w in &op.writebacks {
                self.write_uses(w, live);
            }
            for &(v, _) in &op.element_writes {
                live.insert(Slot::Value(v), Demand::Whole);
            }
            for r in &op.requirements {
                live.insert(Slot::Value(r.argument), Demand::Whole);
            }
            for t in op
                .result_transfers
                .iter()
                .chain(op.requirements.iter().flat_map(|r| &r.allowed))
                .chain(op.visit_result.iter().flat_map(|(_, _, ts)| ts))
            {
                live.insert(self.source(t), Demand::Whole);
            }
        }
        if let Some(pins) = f.index_pins.get(&node) {
            for (g, v) in pins {
                live.remove(&Slot::Pin(*v));
                self.group_demand(g, live);
            }
        }
    }
}

// A block can run with different pending exits. Intern the route environments
// once so both fixed points and diagnostic walks use exactly the same edges.
type Point = (BlockId, usize);
type Routes = BTreeMap<mir::PendingExitId, u32>;
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum VisitOutcome {
    More,
    Break,
    Exit(LocalId),
}

#[derive(Clone, Copy)]
pub(super) enum Pass<'a> {
    Propagate,
    Validate(&'a States),
    /// Observe all publications at one instruction, never fed back into dataflow.
    Summarize,
}

#[derive(Default)]
pub(super) struct Liveness<'a> {
    pub points: Vec<BTreeMap<Node, Live<'a>>>,
    // Original MIR edge index (also the refinement key), successor context.
    pub edges: BTreeMap<Point, Vec<(usize, usize)>>,
    pub visit_returns: BTreeMap<Point, VisitOutcome>,
    // Each synthetic exit slot belongs to exactly one dispatch.
    pub dispatches: BTreeMap<LocalId, mir::EnvironmentId>,
}

impl Body {
    // Only keep a selector until its last dispatch or forwarding operation.
    // In particular a single break/continue arm can leave cleanup without
    // a second dispatch. Its tag must not survive around the loop.
    fn needed_routes(&self) -> BTreeSet<(BlockId, mir::PendingExitId)> {
        let mut pred: BTreeMap<BlockId, Vec<BlockId>> = BTreeMap::new();
        let mut pending = Vec::new();
        let mut defined = BTreeSet::new();
        let facts = self.facts();
        for (&(bb, _), refinements) in &facts.refinements {
            for r in refinements {
                if let Some(&spec) = facts.accessor_results.get(&r.source) {
                    pending.push((bb, spec));
                }
            }
        }
        for (bb, block) in self.blocks.iter_enumerated() {
            for next in block.terminator.successors(&self.semantics) {
                pred.entry(next).or_default().push(bb);
            }
            match block.terminator {
                Terminator::OpenAccessor(id) => {
                    defined.insert((bb, self.semantics.opens[id].pending_spec));
                }
                Terminator::DispatchPending(id) => {
                    pending.push((bb, self.semantics.dispatches[id].spec))
                }
                _ => (),
            }
            for inst in &block.instructions {
                match inst.kind {
                    InstKind::BeginExit { spec, .. } => {
                        defined.insert((bb, spec));
                    }
                    InstKind::ForwardPending {
                        from_spec, to_spec, ..
                    } => {
                        defined.insert((bb, to_spec));
                        pending.push((bb, from_spec));
                    }
                    _ => (),
                }
            }
        }
        let mut needed = BTreeSet::new();
        while let Some((bb, spec)) = pending.pop() {
            if !defined.contains(&(bb, spec)) && needed.insert((bb, spec)) {
                pending.extend(pred.get(&bb).into_iter().flatten().map(|&p| (p, spec)));
            }
        }
        needed
    }
    fn routes(&self, bb: BlockId, mut routes: Routes) -> Vec<(usize, BlockId, Routes)> {
        let block = &self.blocks[bb];
        let tables = &self.semantics;
        for inst in &block.instructions {
            match &inst.kind {
                InstKind::BeginExit {
                    spec, route_index, ..
                } => {
                    routes.insert(*spec, *route_index);
                }
                InstKind::ForwardPending {
                    from_spec,
                    to_spec,
                    route_map,
                    ..
                } => {
                    if let Some(src) = routes.remove(from_spec) {
                        let dst = route_map
                            .iter()
                            .find(|pair| pair.0 == src)
                            .expect("forwarded route")
                            .1;
                        routes.insert(*to_spec, dst);
                    }
                }
                _ => (),
            }
        }
        block
            .terminator
            .edges(tables)
            .into_iter()
            .enumerate()
            .filter_map(|(idx, edge)| {
                let mut next = routes.clone();
                match block.terminator {
                    Terminator::OpenAccessor(id) if idx == 1 => {
                        let spec = tables.opens[id].pending_spec;
                        let miss = tables.pending_specs[spec]
                            .routes
                            .iter()
                            .position(|r| r.route == mir::PendingRoute::Miss)
                            .expect("accessor miss");
                        next.insert(spec, miss as u32);
                    }
                    Terminator::DispatchPending(id) => {
                        let dispatch = &tables.dispatches[id];
                        let route = dispatch.arms[idx].route_index;
                        if next.get(&dispatch.spec).is_some_and(|r| *r != route) {
                            return None;
                        }
                        next.insert(dispatch.spec, route);
                    }
                    _ => (),
                }
                // Acquisition failure skips the caller entirely. Keep that
                // partition through the Result join until its tag is tested.
                let facts = self.facts();
                if let Some(refinements) = facts.refinements.get(&(bb, idx)) {
                    for r in refinements {
                        if let Some(spec) = facts.accessor_results.get(&r.source)
                            && let Some(&route) = next.get(spec)
                        {
                            let tag = match tables.pending_specs[*spec].routes[route as usize].route
                            {
                                mir::PendingRoute::Miss => VariantId::Err,
                                mir::PendingRoute::Normal => VariantId::Ok,
                                _ => continue,
                            };
                            if (tag == r.tag) != r.matches {
                                return None;
                            }
                        }
                    }
                }
                Some((idx, edge.target, next))
            })
            .collect()
    }
}

// Ownership liveness includes destruction. For the advisory, follow only
// actual accesses, stopping at a whole replacement (including a loop rebind).
pub(super) fn warn_unread(
    body: &Body,
    live: &Liveness<'_>,
    locals: &[CheckedLocal],
    bindings: &BTreeMap<Span, Span>,
    warnings: &mut Vec<Diagnostic>,
) {
    if !locals
        .iter()
        .any(|local| bindings.contains_key(&local.span))
    {
        return;
    }
    let facts = body.facts();
    let mut unread = BTreeSet::new();
    let mut read = BTreeSet::new();
    for &(bb, context) in live.edges.keys() {
        for (i, inst) in body.blocks[bb].instructions.iter().enumerate() {
            if !matches!(inst.kind, InstKind::Store(_)) || facts.stores.contains_key(&inst.id) {
                continue;
            }
            let Some(Slot::Local(id)) = body.defined_slot(inst) else {
                continue;
            };
            if !bindings.contains_key(&locals[id.0].span) || read.contains(&id) {
                continue;
            }
            unread.insert(id);
            if live.initial_read(body, id, (bb, context, i + 1)) {
                read.insert(id);
            }
        }
    }
    for id in unread.difference(&read) {
        let local = &locals[id.0];
        let kind = if matches!(local.ty, Type::Result { .. }) {
            "Result"
        } else {
            "@must_use value"
        };
        let mut warning = Diagnostic::new("V1012", crate::diag::DiagClass::Warning,
            format!("initial {kind} bound to `{}` is never read", local.name))
            .at(local.span)
            .hint("Ordinary destruction still runs at replacement or scope exit. Discarding earlier can change cleanup timing.");
        warning
            .related
            .push((bindings[&local.span], format!("{kind} produced here")));
        warnings.push(warning);
    }
}

impl Liveness<'_> {
    fn initial_read(&self, body: &Body, id: LocalId, start: (BlockId, usize, usize)) -> bool {
        let facts = body.facts();
        let slot = Slot::Local(id);
        let mut pending = vec![start];
        let mut seen = BTreeSet::new();
        'paths: while let Some((bb, context, start)) = pending.pop() {
            if !self.points[context][&(bb, start)].contains_key(&slot)
                || !seen.insert((bb, context, start))
            {
                continue;
            }
            let code = &body.blocks[bb];
            for inst in &code.instructions[start..] {
                if let Some(access) = inst.result.and_then(|v| facts.accesses.get(&v))
                    && body.local(access.root) == id
                {
                    return true;
                }
                if let Some(store) = facts.stores.get(&inst.id)
                    && body.local(store.root) == id
                {
                    if store.observes_root() || !store.path.is_empty() {
                        return true;
                    }
                    continue 'paths;
                }
                if body.defined_slot(inst) == Some(slot) {
                    continue 'paths;
                }
            }
            let edges = code.terminator.edges(&body.semantics);
            for &(edge, target) in &self.edges[&(bb, context)] {
                pending.push((edges[edge].target, target, 0));
            }
        }
        false
    }
}

pub(super) fn liveness<'a>(
    body: &'a Body,
    program: &CheckedProgram,
    captures: &CaptureBindings,
) -> Liveness<'a> {
    let mut predecessors: BTreeMap<Point, Vec<Point>> = BTreeMap::new();
    let mut live = Liveness::default();
    let mut work = VecDeque::new();
    let mut queued = BTreeSet::new();
    let pinned: BTreeSet<_> = body
        .facts()
        .index_pins
        .values()
        .flatten()
        .map(|(_, v)| *v)
        .collect();
    let needed = if body.semantics.dispatches.is_empty() {
        BTreeSet::new()
    } else {
        body.needed_routes()
    };
    for (&id, env) in &body.facts().environments {
        for (slot, _, _) in &env.captures.visit_result {
            live.dispatches.insert(body.local(*slot), id);
        }
    }
    // Keep distinct published exits separate through shared defer chains.
    // A local break writes to the caller but doesn't start another visit.
    let mut contexts = BTreeMap::from([((Routes::new(), VisitOutcome::More), 0)]);
    let mut pending = vec![(body.entry, 0, Routes::new(), VisitOutcome::More)];
    while let Some((bb, context, routes, mut outcome)) = pending.pop() {
        let point = (bb, context);
        if !queued.insert(point) {
            continue;
        }
        live.points
            .resize_with(live.points.len().max(context + 1), BTreeMap::new);
        live.points[context].insert((bb, 0), Live::new());
        work.push_front(point);
        if captures.is_visitor {
            for inst in &body.blocks[bb].instructions {
                if let Some(store) = body.facts().stores.get(&inst.id)
                    && let slot = body.local(store.root)
                    && captures.exit_slots.contains(&slot)
                {
                    outcome = VisitOutcome::Exit(slot);
                }
            }
            if outcome == VisitOutcome::More
                && let Some((Exit::Return, Some(value), _)) = body.facts().exits.get(&bb)
                && let Some(InstKind::Aggregate(mir::AggregateKind::Variant(tag), _)) =
                    body.definition(*value)
                && *tag == program.builtins.control_case(true)
            {
                outcome = VisitOutcome::Break;
            }
            if matches!(body.blocks[bb].terminator, Terminator::Return(_)) {
                live.visit_returns.insert(point, outcome);
            }
        }
        let edges = live.edges.entry(point).or_default();
        for (idx, next, mut routes) in body.routes(bb, routes) {
            routes.retain(|&spec, _| needed.contains(&(next, spec)));
            let n = contexts.len();
            let target = *contexts.entry((routes.clone(), outcome)).or_insert(n);
            predecessors.entry((next, target)).or_default().push(point);
            edges.push((idx, target));
            pending.push((next, target, routes, outcome));
        }
    }
    while let Some((bb, context)) = work.pop_front() {
        queued.remove(&(bb, context));
        let block = &body.blocks[bb];
        let mut incoming = Live::new();
        let edges = block.terminator.edges(&body.semantics);
        for &(idx, target) in &live.edges[&(bb, context)] {
            let e = edges[idx];
            let params = &body.blocks[e.target].params;
            // A conditional index completes at a block parameter rather than
            // an instruction. Keep the prefix pinned through every arm.
            for &param in params {
                if pinned.contains(&param) {
                    incoming.insert(Slot::Pin(param), Demand::Whole);
                }
            }
            for (&slot, d) in &live.points[target][&(e.target, 0)] {
                if matches!(slot,Slot::Value(v) if params.contains(&v)) {
                    continue;
                }
                incoming
                    .entry(slot)
                    .and_modify(|demand| demand.merge(d))
                    .or_insert_with(|| d.clone());
            }
            incoming.extend(e.arguments.iter().map(|&v| (Slot::Value(v), Demand::Whole)));
            for r in body
                .facts()
                .refinements
                .get(&(bb, idx))
                .into_iter()
                .flatten()
            {
                incoming.insert(Slot::Value(r.source), Demand::Whole);
                if let Some((l, _)) = &r.place {
                    incoming.insert(Slot::Local(body.local(*l)), Demand::Whole);
                }
            }
        }
        for i in (0..=block.instructions.len()).rev() {
            body.uses((bb, i), &mut incoming, &pinned);
            if i == 0 && incoming != live.points[context][&(bb, 0)] {
                for &p in predecessors.get(&(bb, context)).into_iter().flatten() {
                    if queued.insert(p) {
                        work.push_back(p);
                    }
                }
            }
            live.points[context].insert((bb, i), incoming.clone());
        }
    }
    // A pin is acquired immediately before the first index instruction.
    for (point, pins) in &body.facts().index_pins {
        for (_, v) in pins {
            for points in &mut live.points {
                if let Some(at) = points.get_mut(point) {
                    at.insert(Slot::Pin(*v), Demand::Whole);
                }
            }
        }
    }
    live
}

impl Analyzer<'_> {
    pub(super) fn facts(&self) -> &sem::Ownership {
        self.body.facts()
    }
    pub(super) fn expr(&self, slot: Slot) -> Option<ExprId> {
        let Slot::Value(v) = slot else { return None };
        let f = self.facts();
        f.accesses
            .get(&v)
            .map(|g| g.expr)
            .or_else(|| f.inspected.get(&v)?.last().copied())
            .or_else(|| f.expressions.get(&v).copied())
    }
    pub(super) fn footprint(&self, p: &Option<(mir::LocalId, Path)>) -> Option<Footprint> {
        p.as_ref().map(|(l, path)| Footprint {
            root: self.body.local(*l),
            path: path.clone(),
        })
    }
    pub(super) fn transfers(&self, ts: &[sem::Transfer]) -> Vec<Transfer<Slot>> {
        ts.iter()
            .map(|t| Transfer {
                slot: self.body.source(t),
                component: t.component.clone(),
                mode: t.mode.clone(),
                place: self.footprint(&t.place),
                window: t.window,
                coerced: t.coerced,
            })
            .collect()
    }
    pub(super) fn fixed(&self, state: &mut State, v: ValueId) {
        if let Some(flow) = self.facts().flows.get(&v) {
            for origin in flow
                .temporary
                .map(|(id, span)| BackingOrigin::Temporary(id, span))
                .into_iter()
                .chain(
                    flow.static_origin
                        .then_some(BackingOrigin::Known(Origin::Static)),
                )
            {
                state
                    .values
                    .entry(Slot::Value(v))
                    .or_default()
                    .insert(Dependency {
                        visit_guard: None,
                        origin,
                        component: vec![],
                        role: DependencyRole::Provenance,
                        loan: None,
                        carrier: None,
                        lent: None,
                        via: None,
                        pointwise: false,
                    });
            }
        }
    }
    fn regional(&self, state: &State, span: Span, validate: bool) -> Result<()> {
        if validate
            && let Some(receiver) = self
                .params
                .first()
                .filter(|p| p.regions.iter().any(|g| !g.writeback_from.is_empty()))
        {
            self.check_regional_writes(receiver, state, span)?;
        }
        Ok(())
    }
    fn apply_writeback(&self, state: &mut State, w: &sem::Writeback, pass: Pass<'_>) -> Result<()> {
        let validate = matches!(pass, Pass::Validate(_));
        self.writeback(state, w, validate)?;
        self.regional(state, w.span, validate)?;
        // Validate the whole publication, including the destination region,
        // before retiring overwritten sources. The single-instruction summary
        // keeps them so an enclosing closure checks its caller's grants too.
        if !matches!(pass, Pass::Summarize)
            && w.incoming
                .iter()
                .any(|t| matches!(t.mode, TransferMode::Guarded(VisitGuard::Transient, _)))
        {
            for deps in state.values.values_mut() {
                deps.retain(|d| d.visit_guard != Some(VisitGuard::Transient));
            }
        }
        Ok(())
    }
    fn changes(&self, state: &mut State, op: &sem::Operation, pass: Pass<'_>) -> Result<()> {
        let validate = matches!(pass, Pass::Validate(_));
        if validate {
            for m in &op.visit_moves {
                self.check_move(
                    &Footprint {
                        root: self.body.local(m.root),
                        path: m.path.clone(),
                    },
                    m.span,
                )?;
            }
            for r in &op.requirements {
                self.require(state, r)?;
            }
        }
        // Resolve nested descriptors with their pre-call slice bounds
        // before opaque element mutation widens the selected cells.
        for w in &op.writebacks {
            self.apply_writeback(state, w, pass)?;
        }
        for (v, w) in &op.element_writes {
            self.rebind_elements(state, *v, w, validate)?;
            self.regional(state, w.span, validate)?;
        }
        for (l, v, ts) in &op.visit_result {
            self.visit_result(
                state,
                &Slot::Local(self.body.local(*l)),
                &self.expr(Slot::Value(*v)).unwrap(),
                &self.transfers(ts),
            );
        }
        Ok(())
    }
    fn group(
        &self,
        state: &mut State,
        node: Node,
        out: Slot,
        g: &sem::AccessGroup,
        validate: bool,
    ) -> Result<()> {
        let mut combined = Dependencies::new();
        for a in &g.accesses {
            self.access(state, node, &out, g, a, validate)?;
            // Restore subplace paths relative to the captured receiver.
            let relative = &a.path[g.base_len..];
            let prefix = match relative.split_last() {
                Some((Part::Region(_), fields)) => fields,
                _ => relative,
            };
            for mut dep in state.values.remove(&out).unwrap_or_default() {
                dep.component.splice(..0, prefix.iter().copied());
                combined.insert(dep);
            }
        }
        state.values.insert(out, combined);
        Ok(())
    }
    fn apply_effect(
        &self,
        state: &mut State,
        node: Node,
        op: &Op,
        span: Span,
        pass: Pass<'_>,
    ) -> Result<()> {
        let validate = matches!(pass, Pass::Validate(_));
        let body = self.body;
        match *op {
            Op::EndStep { receiver, ref span } => self.end_step(
                state,
                node,
                &self.expr(Slot::Value(receiver)).unwrap(),
                span,
                validate,
            )?,
            Op::BindAlias {
                local,
                source,
                ref from,
            } => self.bind_alias(state, &body.local(local), &Slot::Value(source), from),
            Op::BindProjection {
                binding,
                receiver,
                ref collection,
                ..
            } => {
                let collection = collection.as_ref().map(|(_, ds)| {
                    let g = &self.facts().accesses[&receiver];
                    (
                        Footprint {
                            root: body.local(g.root),
                            path: g.accesses[0].path[..g.base_len].to_vec(),
                        },
                        ds.to_vec(),
                    )
                });
                self.bind_projection(
                    state,
                    &body.local(binding),
                    &Slot::Value(receiver),
                    &collection,
                );
            }
            Op::EndProjection {
                activation,
                binding,
            } => {
                if let Some(op) = self.facts().projections.get(&activation) {
                    for w in &op.release_writebacks {
                        self.apply_writeback(state, w, pass)?;
                    }
                }
                self.end_projection(state, node, &body.local(binding), validate)?;
            }
            Op::DrainScope { registrar } => {
                self.drain_scope(node, state, body.local(registrar), validate)?
            }
            Op::DrainGpu { slot, .. } => state.gpu.retain(|job| job.scope != slot.index()),
            Op::StorageDead { local }
                if matches!(body.locals[local].kind, mir::LocalKind::GpuRegistrar { .. }) =>
            {
                self.end_gpu_scope(state, node, &local.index(), &span, validate)?
            }
            Op::DropLocal { local } => {
                if validate
                    && let Some(&backing_val) = self.facts().temp_backing_values.get(&local)
                    && let Some((borrower, site)) = self
                        .facts()
                        .flows
                        .get(&backing_val)
                        .and_then(|f| f.temporary)
                {
                    let escaped = self.live.points[self.context][&(node.0, node.1 + 1)]
                        .keys()
                        .filter_map(|slot| state.values.get(slot))
                        .flatten()
                        .any(|dep| {
                            matches!(dep.origin, BackingOrigin::Temporary(id, _) if id == borrower)
                        });
                    if escaped {
                        let mut error = Diagnostic::invalid(
                            "V1005",
                            "view of temporary storage cannot outlive its backing",
                        )
                        .at(span);
                        error
                            .related
                            .push((site, "temporary backing storage is acquired here".into()));
                        return Err(error);
                    }
                }
            }
            Op::StorageDead { local } => {
                if let Some(l) = body.locals[local].checked_local {
                    self.end_local(state, node, &l, validate)?;
                }
            }
            Op::EnterScope { registrar, .. } => {
                self.value(state, &Slot::Local(body.local(registrar)), &[], validate)?
            }
            _ => (),
        }
        Ok(())
    }
    pub(super) fn apply(&self, node: Node, state: &mut State, pass: Pass<'_>) -> Result<()> {
        let states = match pass {
            Pass::Validate(states) => Some(states),
            _ => None,
        };
        let validate = states.is_some();
        let body = self.body;
        let f = self.facts();
        let tables = &body.semantics;
        if let Some(pins) = f.index_pins.get(&node) {
            for (g, v) in pins {
                self.group(state, node, Slot::Pin(*v), g, validate)?;
            }
        }
        if let Some(op) = body.operation(node) {
            self.changes(state, op, pass)?;
        }
        let Some(inst) = body.inst(node) else {
            if validate && let Some((exit, payload, span)) = f.exits.get(&node.0) {
                self.exit(state, exit, &payload.map(Slot::Value), span)?;
            }
            return Ok(());
        };
        let span = body.source.span(inst.origin);
        if let Some(a) = f.stores.get(&inst.id) {
            // The prepared destination is consumed by this write, not a
            // competing loan. It stays live through evaluation of the RHS.
            match inst.kind {
                InstKind::Store(id)
                    if let StoreTarget::Address(addr) = tables.stores[id].target =>
                {
                    state.values.remove(&Slot::Value(addr));
                }
                InstKind::Call(id) if a.replaced.is_some() => {
                    let dst = tables.calls[id]
                        .args
                        .iter()
                        .find(|a| a.parameter == 0)
                        .unwrap();
                    state.values.remove(&Slot::Value(dst.value));
                }
                _ => (),
            }
            self.assign(state, node, a, states)?;
            self.regional(state, a.span, validate)?;
            return Ok(());
        }
        match inst.kind {
            InstKind::Effect(ref op) => return self.apply_effect(state, node, op, span, pass),
            InstKind::Store(id) => {
                if let Some(out) = body.defined_slot(inst) {
                    self.value(
                        state,
                        &out,
                        &[(vec![], Slot::Value(tables.stores[id].value), vec![])],
                        validate,
                    )?;
                }
            }
            _ => (),
        }
        let Some(v) = inst.result else { return Ok(()) };
        let out = Slot::Value(v);
        state.values.remove(&out);
        state.receivers.remove(&out);
        if let Some(g) = f.accesses.get(&v) {
            self.group(state, node, out, g, validate)?;
        }
        match inst.kind {
            InstKind::Call(id) => {
                if let Some(op) = f.calls.get(&id) {
                    if let Some(inputs) = &op.gpu_admit {
                        let mir::MirCallTarget::Builtin(
                            mir::MirBuiltinOp::GpuSubmit { registrar, .. }
                            | mir::MirBuiltinOp::GpuDownload { registrar },
                        ) = tables.calls[id].target
                        else {
                            unreachable!()
                        };
                        gpu::admit(
                            self,
                            state,
                            out,
                            registrar.index(),
                            &inputs.iter().copied().map(Slot::Value).collect::<Vec<_>>(),
                            span,
                            validate,
                        )?;
                    } else if let Some(handle) = op.gpu_wait {
                        gpu::wait(state, out, Slot::Value(handle));
                    } else if let Some((source, at)) = op.split {
                        self.split(
                            state,
                            &out,
                            &Slot::Value(source),
                            &self.expr(out).unwrap(),
                            &at,
                        );
                    } else {
                        self.call_result(
                            state,
                            &out,
                            &self.transfers(&op.result_transfers),
                            &op.carriers,
                        );
                    }
                }
            }
            InstKind::MakeEnvironment(id) => {
                if let Some(plan) = f.environments.get(&id) {
                    let captures: Vec<_> = tables.environments[id]
                        .captures
                        .iter()
                        .map(|c| {
                            (
                                Slot::Value(c.value),
                                c.acquisition,
                                body.source.span(body.values[c.value].origin),
                            )
                        })
                        .collect();
                    self.environment(state, &out, &captures, plan.dependent, validate)?;
                }
            }
            InstKind::Spawn {
                registrar,
                task_env,
                ..
            } => self.spawn(state, v, registrar, task_env, validate)?,
            InstKind::JoinTask(handle) => scope::join_task(state, out, Slot::Value(handle)),
            InstKind::BeginExit {
                payload: Some(src), ..
            }
            | InstKind::ForwardPending { pending: src, .. }
            | InstKind::PrepareCrossing { pending: src, .. }
            | InstKind::ExtractPendingPayload { pending: src, .. } => {
                self.value(state, &out, &[(vec![], Slot::Value(src), vec![])], validate)?
            }
            _ => (),
        }
        let indexed = if let Some(read) = f.indices.get(&v)
            && let Some(src) = read.source
        {
            Some(self.read_index(state, node, read, &Slot::Value(src), validate)?)
        } else {
            None
        };
        if let Some(flow) = f.flows.get(&v) {
            if let Some(r) = &flow.refinement {
                self.refine(state, r);
            }
            if let Some(values) = indexed.filter(|_| !flow.structural_only) {
                state.values.insert(out, values);
            } else if !flow.structural_only && !flow.inputs.is_empty() {
                let inputs: Vec<_> = flow
                    .inputs
                    .iter()
                    .map(|(to, src, from)| (to.clone(), Slot::Value(*src), from.clone()))
                    .collect();
                self.value(state, &out, &inputs, validate)?;
            }
            self.fixed(state, v);
        }
        state.values.remove(&Slot::Pin(v));
        Ok(())
    }
}
