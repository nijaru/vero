//! Emit one legalized device function. Locals and block arguments use Function
//! storage; descriptor identities stay static and ordinary SSA values stay in IDs.
use super::*;
use crate::mir::{
    self, AggregateKind, BlockId, DeviceInst, IndexVec, Inst, InstKind as I, LocalId, LocalKind,
    MirBuiltinOp, MirCallTarget, MirTy, ObligationOp, PlaceId, PlaceProjection as Projection,
    Region, RegionTree, RepeatLen, StoreTarget, Structure, Terminator, ValueId, ValueProjection,
    verify::Dominators,
};

type DeviceBody = mir::Body<Type, Specialized>;

struct Frame<'a> {
    body: &'a DeviceBody,
    labels: IndexVec<BlockId, Id>,
    dom: Dominators,
    current: BlockId,
    descriptors: BTreeMap<LocalId, BlockId>,
    locals: IndexVec<LocalId, Place>,
    values: IndexVec<ValueId, Val>,
    params: BTreeMap<ValueId, Place>,
    environments: Vec<Vec<Val>>,
}
impl Place {
    // A row can move within one tile. Only its offset travels at runtime.
    fn slot_copy(&mut self, value: Val, span: Span) -> Result<(Id, Id)> {
        if let Self::Local(slot) = self {
            return Ok((*slot, value.data(span)?));
        }
        let (Self::Row { slot, backing }, Val::Row(tile, offset)) = (self, value) else {
            return Err(unsupported(span));
        };
        if *backing.get_or_insert(tile) != tile {
            return Err(unsupported(span));
        }
        Ok((*slot, offset))
    }
}
impl Frame<'_> {
    fn bind_descriptor(
        &mut self,
        local: LocalId,
        value: Val,
        span: Span,
    ) -> Result<Option<(Id, Id)>> {
        if let Place::Row { backing, .. } = self.locals[local] {
            let copy = self.locals[local].slot_copy(value, span)?;
            if backing.is_none() {
                self.descriptors.insert(local, self.current);
            }
            return Ok(Some(copy));
        }
        // Static descriptors have no slot or runtime phi. Emission order is
        // not a reaching-definition analysis: require one immutable identity.
        if matches!(value, Val::View(_) | Val::Tile(_)) {
            match self.locals[local] {
                Place::Static(Val::UnboundStatic) => {
                    self.descriptors.insert(local, self.current);
                }
                Place::Static(old) if old == value => return Ok(None),
                _ => return Err(unsupported(span)),
            }
        } else if matches!(
            self.locals[local],
            Place::Static(Val::UnboundStatic | Val::View(_) | Val::Tile(_))
        ) {
            return Err(unsupported(span));
        }
        self.locals[local] = Place::Static(value);
        Ok(None)
    }
    fn address(&self, v: ValueId, span: Span) -> Result<PlaceId> {
        match self.values[v] {
            Val::Address(id) => Ok(id),
            _ => Err(unsupported(span)),
        }
    }
    fn ty(&self, v: ValueId) -> &Type {
        match &self.body.values[v].ty {
            MirTy::Value(t) | MirTy::PlaceRef(t) => t,
            MirTy::PendingExit(s) => self.body.semantics.pending_specs[*s]
                .singleton_payload()
                .and_then(MirTy::as_value)
                .unwrap_or(&Type::Void),
            _ => &Type::Void,
        }
    }
    fn captures(&self, value: Val, span: Span) -> Result<Vec<Val>> {
        let Val::Environment(i) = value else {
            return Err(unsupported(span));
        };
        Ok(self.environments[i].clone())
    }
}

impl Body<'_, '_> {
    pub(super) fn typed(&mut self, ty: &Type, id: Id) -> Result<Val> {
        Ok(match self.m.program.gpu.kind(ty) {
            Some(kind @ (GpuType::Tile | GpuType::TileRow)) => {
                let (_, args) = self.m.program.gpu.descriptor(ty).unwrap();
                let st = self.m.ty(&args[0], self.span)?;
                let &(var, _) = self
                    .m
                    .scratch
                    .get(&st)
                    .ok_or_else(|| unsupported(self.span))?;
                let tile = Tile { var, base: id };
                if kind == GpuType::Tile {
                    Val::Tile(tile)
                } else {
                    Val::Row(tile, id)
                }
            }
            Some(GpuType::Block | GpuType::Grid) => Val::Void,
            _ if matches!(ty, Type::Void | Type::Never) => Val::Void,
            _ => Val::Data(id),
        })
    }
    fn descriptor_type(&self, ty: &Type) -> bool {
        matches!(
            self.m.program.gpu.kind(ty),
            Some(GpuType::Span | GpuType::MutSpan | GpuType::Partition | GpuType::Tile)
        )
    }
    fn slot_place(&mut self, ty: &Type) -> Result<Place> {
        let st = self.m.ty(ty, self.span)?;
        let slot = self.slot(st);
        Ok(if self.m.program.gpu.kind(ty) == Some(GpuType::TileRow) {
            Place::Row {
                slot,
                backing: None,
            }
        } else {
            Place::Local(slot)
        })
    }
    fn static_type(&self, ty: &Type) -> bool {
        matches!(
            ty,
            Type::Void | Type::Never | Type::Closure(_) | Type::CaptureAddress
        ) || matches!(
            self.m.program.gpu.kind(ty),
            Some(GpuType::Grid | GpuType::Block)
        ) || self.descriptor_type(ty)
    }
    pub(super) fn emit_mir(&mut self, id: FnId, args: &[Val]) -> Result<()> {
        let source = self
            .m
            .mir
            .functions
            .get(&id)
            .ok_or_else(|| unsupported(self.span))?;
        let legalized = mir::device::legalize_device_body(self.m.program, source)
            .map_err(|_| unsupported(self.span))?;
        let body = &legalized.0;
        let Structure::Structured(tree) = &body.structure else {
            return Err(unsupported(self.span));
        };
        let mut frame = self.frame(body, args)?;
        self.emit_blocks(&mut frame, tree)
    }

    fn frame<'a>(&mut self, body: &'a DeviceBody, args: &[Val]) -> Result<Frame<'a>> {
        let mut f = Frame {
            body,
            labels: IndexVec::new(),
            dom: Dominators::compute(body),
            current: body.entry,
            descriptors: BTreeMap::new(),
            locals: IndexVec::new(),
            values: IndexVec::new(),
            params: BTreeMap::new(),
            environments: vec![],
        };
        // A closure's host tuple may contain CaptureAddress fields. Device
        // environments instead retain the captured SSA values and descriptors.
        let environments: BTreeSet<_> = body
            .blocks
            .iter()
            .flat_map(|b| &b.instructions)
            .filter(|i| matches!(i.kind, I::MakeEnvironment(_)))
            .filter_map(|i| i.result)
            .collect();
        let backings: BTreeSet<_> = body
            .semantics
            .stores
            .iter()
            .filter_map(|s| {
                let StoreTarget::Place(p) = s.target else {
                    return None;
                };
                let p = &body.places[p];
                (p.projections.is_empty() && environments.contains(&s.value)).then_some(p.root)
            })
            .collect();
        for (id, local) in body.locals.iter_enumerated() {
            let input = match local.kind {
                LocalKind::Param { index, .. } => Some(args[index]),
                _ => None,
            };
            let place = if self.descriptor_type(&local.ty) {
                match input {
                    None => Place::Static(Val::UnboundStatic),
                    Some(v @ (Val::View(_) | Val::Tile(_))) => Place::Static(v),
                    _ => return Err(unsupported(self.span)),
                }
            } else if backings.contains(&id) || self.static_type(&local.ty) {
                Place::Static(input.unwrap_or(Val::Void))
            } else {
                let mut place = self.slot_place(&local.ty)?;
                if let Some(x) = input {
                    let (slot, value) = place.slot_copy(x, self.span)?;
                    self.store(slot, value);
                }
                place
            };
            f.locals.push(place);
        }
        for _ in body.values.iter() {
            f.values.push(Val::Void);
        }
        for block in body.blocks.iter() {
            f.labels.push(self.m.id());
            for &v in &block.params {
                if self.descriptor_type(f.ty(v)) {
                    f.values[v] = Val::UnboundStatic;
                } else if !self.static_type(f.ty(v)) {
                    f.params.insert(v, self.slot_place(f.ty(v))?);
                }
            }
        }
        Ok(f)
    }

    fn emit_blocks(&mut self, f: &mut Frame<'_>, tree: &RegionTree) -> Result<()> {
        let body = f.body;
        self.jump(f.labels[body.entry]);
        let order = f.dom.reverse_postorder().to_vec();
        let inherited = self.loop_depth;
        let loops = tree
            .markers
            .iter()
            .filter_map(|(&h, r)| match *r {
                Region::Loop {
                    continuing, merge, ..
                } => Some((h, continuing, merge)),
                _ => None,
            })
            .collect::<Vec<_>>();
        let inside =
            |dom: &Dominators, bb, (h, _, m)| dom.dominates(h, bb) && !dom.dominates(m, bb);
        let boundary = |dom: &Dominators, bb, target| {
            loops
                .iter()
                .any(|&l @ (_, c, m)| (target == c || target == m) && inside(dom, bb, l))
        };
        // Nested pattern failures share a MIR continuation. Route each failure
        // through the innermost enclosing merge, then out one level at a time.
        struct Join {
            header: BlockId,
            label: Id,
            next: Id,
        }
        let mut joins = BTreeMap::<BlockId, Vec<Join>>::new();
        for &h in &order {
            if let Some(&Region::Selection { merge }) = tree.markers.get(&h)
                && !boundary(&f.dom, h, merge)
            {
                let chain = joins.entry(merge).or_default();
                let parent = chain
                    .iter()
                    .rev()
                    .find(|outer| f.dom.dominates(outer.header, h));
                let next = parent.map_or(f.labels[merge], |outer| outer.label);
                let id = if chain.is_empty() && f.dom.dominates(h, merge) {
                    next
                } else {
                    self.m.id()
                };
                chain.push(Join {
                    header: h,
                    label: id,
                    next,
                });
            }
        }
        let mut latches = BTreeMap::new();
        for &bb in &order {
            f.current = bb;
            if let Some(chain) = joins.get(&bb) {
                for join in chain.iter().rev() {
                    if join.label != join.next {
                        self.label(join.label);
                        self.jump(join.next);
                    }
                }
            }
            let block = &body.blocks[bb];
            self.loop_depth = inherited + loops.iter().filter(|&&l| inside(&f.dom, bb, l)).count();
            let marker = tree.markers.get(&bb);

            self.label(f.labels[bb]);
            for &v in &block.params {
                if let Some(&place) = f.params.get(&v) {
                    f.values[v] = self.read_place(place, f.ty(v))?;
                } else if matches!(f.values[v], Val::UnboundStatic) {
                    return Err(unsupported(self.span));
                }
            }
            for i in &block.instructions {
                self.span = body.source.span(i.origin);
                let result = self.instruction(f, i)?;
                if let Some(v) = i.result {
                    f.values[v] = result;
                }
            }
            let label = |b| {
                joins
                    .get(&b)
                    .and_then(|chain| chain.iter().rev().find(|j| f.dom.dominates(j.header, bb)))
                    .map_or(f.labels[b], |j| j.label)
            };
            // Snapshot all sources before assigning any destination (including
            // static parameters). A conditional copy belongs to its edge only.
            let split = matches!(
                block.terminator,
                Terminator::Branch { .. } | Terminator::SwitchVariant { .. }
            );
            let mut trampolines = Vec::new();
            let mut bindings = Vec::new();
            let mut target = |s: &mut Self, edge: &mir::Edge, dest: Id| -> Result<Id> {
                if body.blocks[edge.target].params.len() != edge.arguments.len() {
                    return Err(unsupported(s.span));
                }
                let mut copies = Vec::new();
                for (&v, &arg) in body.blocks[edge.target].params.iter().zip(&edge.arguments) {
                    if let Some(place) = f.params.get_mut(&v) {
                        copies.push(place.slot_copy(f.values[arg], s.span)?);
                    } else {
                        bindings.push((v, f.values[arg]));
                    }
                }
                if split && !edge.arguments.is_empty() {
                    let id = s.m.id();
                    trampolines.push((id, copies, dest));
                    Ok(id)
                } else {
                    for (slot, value) in copies {
                        s.store(slot, value);
                    }
                    Ok(dest)
                }
            };
            // A split exit no longer names the loop merge or continue label.
            // Give the conditional its own selection inside the loop; paths
            // through exit trampolines break directly out of that selection.
            let mut dead_merge = None;
            let mut merge = |s: &mut Self| {
                let header = matches!(marker, Some(Region::Loop { .. }));
                if let Some(Region::Loop {
                    continuing, merge, ..
                }) = marker
                {
                    s.raw(Op::LoopMerge, &[label(*merge), label(*continuing), 0]);
                } else if let Some(Region::Selection { merge }) = marker
                    && joins
                        .get(merge)
                        .is_some_and(|chain| chain.iter().any(|j| j.header == bb))
                {
                    s.raw(Op::SelectionMerge, &[label(*merge), 0]);
                    return;
                }
                if !split {
                    return;
                }
                let edges = block.terminator.edges(&body.semantics);
                let boundary = |b| boundary(&f.dom, bb, b);
                let switch = matches!(block.terminator, Terminator::SwitchVariant { .. });
                if header {
                    if !switch
                        && edges.iter().all(|e| e.arguments.is_empty())
                        && edges.iter().any(|e| boundary(e.target))
                    {
                        return;
                    }
                    let test = s.m.id();
                    s.jump(test);
                    s.label(test);
                } else if !edges
                    .iter()
                    .any(|e| boundary(e.target) && (switch || !e.arguments.is_empty()))
                {
                    return;
                }
                // A loop boundary cannot also be a selection merge. Rejoin at
                // the sole interior successor, or end an all-exit selection
                // with a private unreachable merge.
                let bodies: BTreeSet<_> = edges
                    .iter()
                    .map(|e| e.target)
                    .filter(|&b| !boundary(b))
                    .collect();
                let join = match bodies.first() {
                    Some(&b)
                        if bodies.len() == 1
                            && f.dom.dominates(bb, b)
                            && !joins.contains_key(&b) =>
                    {
                        label(b)
                    }
                    _ => *dead_merge.insert(s.m.id()),
                };
                s.raw(Op::SelectionMerge, &[join, 0]);
            };
            match &block.terminator {
                // A match starts with a single edge into a chain of tests.
                // A one-case switch lets successful arms break out of nested
                // selections to the enclosing match merge.
                Terminator::Goto(e) => {
                    let dest = target(self, e, label(e.target))?;
                    if matches!(marker, Some(Region::Selection { .. })) {
                        let zero = self.m.u(0);
                        merge(self);
                        self.terminate(Op::Switch, &[zero, dest]);
                    } else if let Some(&(latch, done, exit)) = latches.get(&bb) {
                        self.jump(latch);
                        self.label(latch);
                        self.branch(done, exit, dest);
                    } else {
                        merge(self);
                        self.jump(dest);
                    }
                }
                Terminator::Branch { condition, yes, no } => {
                    let cond = f.values[*condition].data(self.span)?;
                    // MIR ranges exit before incrementing the inclusive end.
                    // Both paths must reach the single SPIR-V back-edge block;
                    // keep the increment conditional and defer only the exit.
                    let no_label = target(self, no, label(no.target))?;
                    if let Terminator::Goto(back) = &body.blocks[no.target].terminator
                        && loops.contains(&(back.target, bb, yes.target))
                    {
                        let latch = self.m.id();
                        latches.insert(no.target, (latch, cond, label(yes.target)));
                        let done = target(self, yes, latch)?;
                        self.raw(Op::SelectionMerge, &[latch, 0]);
                        self.branch(cond, done, no_label);
                    } else {
                        let yes_label = target(self, yes, label(yes.target))?;
                        merge(self);
                        self.branch(cond, yes_label, no_label);
                    }
                }
                Terminator::SwitchVariant {
                    value,
                    arms,
                    default,
                } => {
                    let tag = self.extract(f.values[*value].data(self.span)?, 0, &Type::U32)?;
                    let fallback = match default {
                        Some(e) => target(self, e, label(e.target))?,
                        None => self.m.id(),
                    };
                    let mut words = vec![tag, fallback];
                    for a in arms {
                        let dest = target(self, &a.edge, label(a.edge.target))?;
                        words.extend([super::super::layout::variant_tag(a.variant), dest]);
                    }
                    merge(self);
                    self.terminate(Op::Switch, &words);
                    if default.is_none() {
                        self.label(fallback);
                        self.terminate(Op::Unreachable, &[]);
                    }
                }
                Terminator::Return(v) => match v.map(|v| f.values[v]).unwrap_or(Val::Void) {
                    Val::Void => self.terminate(Op::Return, &[]),
                    val => self.terminate(Op::ReturnValue, &[val.data(self.span)?]),
                },
                Terminator::DispatchPending(d) => {
                    let [arm] = &*body.semantics.dispatches[*d].arms else {
                        return Err(unsupported(self.span));
                    };
                    let dest = target(self, &arm.edge, label(arm.edge.target))?;
                    self.jump(dest);
                }
                Terminator::Unreachable | Terminator::Trap(_) => {
                    self.terminate(Op::Unreachable, &[])
                }
                _ => return Err(unsupported(self.span)),
            }
            if let Some(join) = dead_merge {
                self.label(join);
                self.terminate(Op::Unreachable, &[]);
            }
            for (v, value) in bindings {
                if self.descriptor_type(f.ty(v)) && !matches!(value, Val::View(_) | Val::Tile(_)) {
                    return Err(unsupported(self.span));
                }
                if !matches!(f.values[v], Val::UnboundStatic | Val::Void) && f.values[v] != value {
                    return Err(unsupported(self.span));
                }
                f.values[v] = value;
            }
            for (id, copies, dest) in trampolines {
                self.label(id);
                for (slot, value) in copies {
                    self.store(slot, value);
                }
                self.jump(dest);
            }
        }
        // A return in every arm can leave a declared merge unreachable.
        for (bb, &id) in f.labels.iter_enumerated() {
            if !f.dom.is_reachable(bb) {
                if let Some(chain) = joins.get(&bb) {
                    for join in chain {
                        if join.label != id {
                            self.label(join.label);
                            self.terminate(Op::Unreachable, &[]);
                        }
                    }
                }
                self.label(id);
                // Even an unconditional break needs a structural back edge.
                if let Some(&(header, _, _)) = loops
                    .iter()
                    .find(|&&(h, c, _)| c == bb && f.dom.is_reachable(h))
                {
                    self.jump(f.labels[header]);
                } else {
                    self.terminate(Op::Unreachable, &[]);
                }
            }
        }
        Ok(())
    }

    fn instruction(&mut self, f: &mut Frame<'_>, i: &Inst) -> Result<Val> {
        let span = self.span;
        let b = f.body;
        let sem = &b.semantics;
        let ty = i.result.map_or(&Type::Void, |v| f.ty(v));
        let data = |v| f.values[v].data(span);
        let result = match &i.kind {
            I::Constant(c) => match &sem.constants[*c].value {
                Literal::Unit => return Ok(Val::Void),
                value => self.m.literal(ty, value, span)?,
            },
            I::BeginExit { spec, payload, .. } if sem.pending_specs[*spec].is_singleton() => {
                return Ok(payload.map_or(Val::Void, |v| f.values[v]));
            }
            I::ExtractPendingPayload { pending, .. } => return Ok(f.values[*pending]),
            I::Effect(
                ObligationOp::StorageDead { .. }
                | ObligationOp::DropLocal { .. }
                | ObligationOp::DropValue { .. },
            ) => return Ok(Val::Void),
            I::Unary(op, x) => {
                let value = data(*x)?;
                if let Some((lane, n)) = lanes(ty) {
                    self.map_lanes(ty, n, |s, j| {
                        let a = s.extract(value, j, lane)?;
                        s.unary(*op, lane, a)
                    })?
                } else {
                    self.unary(*op, ty, value)?
                }
            }
            I::Binary(op, x, y) => {
                let (a, b) = (data(*x)?, data(*y)?);
                if let Some((lane, n)) = lanes(f.ty(*x)) {
                    self.map_lanes(ty, n, |s, j| {
                        let a = s.extract(a, j, lane)?;
                        let b = s.extract(b, j, lane)?;
                        s.binary(*op, lane, a, b)
                    })?
                } else {
                    self.binary(*op, f.ty(*x), a, b)?
                }
            }
            I::Aggregate(k, items) => {
                let args = items.iter().map(|&v| data(v)).collect::<Result<Vec<_>>>()?;
                match k {
                    AggregateKind::Variant(v) => {
                        let tag = self.m.u(super::super::layout::variant_tag(*v));
                        return Ok(Val::Data(self.sum(ty, tag, *v, &args, span)?));
                    }
                    AggregateKind::Repeat(RepeatLen::Concrete(n)) => {
                        return Ok(Val::Data(self.splat(ty, *n, args[0])?));
                    }
                    AggregateKind::Repeat(_) => return Err(unsupported(span)),
                    AggregateKind::Range { .. }
                    | AggregateKind::Tuple
                    | AggregateKind::Array
                    | AggregateKind::Record(_) => (),
                }
                let st = self.m.ty(ty, span)?;
                self.op(Op::CompositeConstruct, st, &args)
            }
            I::Project { base, projection } => {
                use ValueProjection::*;
                let n = match projection {
                    Field(i) | TupleIndex(i) => *i,
                    RangeStart => 0,
                    RangeEnd => 1,
                    RangeInclusive => 2,
                    RangeOpen => 3,
                };
                if let Val::Environment(e) = f.values[*base] {
                    return Ok(f.environments[e][n]);
                }
                self.extract(data(*base)?, n as u32, ty)?
            }
            I::Acquire(a) => {
                let p = self.place(f, sem.accesses[*a].place)?;
                return self.read_place(p, ty);
            }
            // All projection indices are already evaluated SSA operands.
            I::AddressOf(p) => return Ok(Val::Address(*p)),
            I::Store(s) => {
                let s = &sem.stores[*s];
                let id = match s.target {
                    StoreTarget::Place(id) => id,
                    StoreTarget::Address(v) => f.address(v, span)?,
                };
                let p = &b.places[id];
                if p.projections.is_empty()
                    && matches!(f.locals[p.root], Place::Static(_) | Place::Row { .. })
                {
                    if let Some((slot, value)) =
                        f.bind_descriptor(p.root, f.values[s.value], span)?
                    {
                        self.store(slot, value);
                    }
                    return Ok(Val::Void);
                }
                let p = self.place(f, id)?;
                let ty = f.ty(s.value);
                let mut rhs = data(s.value)?;
                if let Some(op) = s.op {
                    let lhs = self.read_place(p, ty)?.data(span)?;
                    rhs = self.binary(op, ty, lhs, rhs)?;
                }
                self.put(p, ty, rhs)?;
                return Ok(Val::Void);
            }
            I::LoadIndex { base, index, .. } => {
                let p = self.place(f, *base)?;
                let (p, _) = self.index(p, &b.places[*base].ty, data(*index)?, f.ty(*index))?;
                return self.read_place(p, ty);
            }
            I::StoreIndex {
                base, index, value, ..
            } => {
                let p = self.place(f, f.address(*base, span)?)?;
                let (p, _) = self.index(p, f.ty(*base), data(*index)?, f.ty(*index))?;
                self.put(p, f.ty(*value), data(*value)?)?;
                return Ok(Val::Void);
            }
            I::MakeEnvironment(e) => {
                let captures = sem.environments[*e]
                    .captures
                    .iter()
                    .map(|c| self.operand(f, c.value))
                    .collect::<Result<_>>()?;
                f.environments.push(captures);
                return Ok(Val::Environment(f.environments.len() - 1));
            }
            I::IsVariant { value, variant } => {
                let tag = self.extract(data(*value)?, 0, &Type::U32)?;
                let expected = self.m.u(super::super::layout::variant_tag(*variant));
                self.ibool(Op::IEqual, tag, expected)
            }
            I::VariantField {
                value,
                variant,
                field,
            } => {
                let n = self.variant_index(f.ty(*value), *variant)?;
                let st = self.m.ty(ty, span)?;
                self.op(Op::CompositeExtract, st, &[data(*value)?, n, *field as u32])
            }
            I::Device(DeviceInst::Barrier { .. }) => {
                self.barrier();
                return Ok(Val::Void);
            }
            I::Device(op) => self.lane_id(matches!(op, DeviceInst::TotalLanes)),
            I::Call(c) => {
                let call = &sem.calls[*c];
                let mut values = vec![Val::Void; call.args.len()];
                let mut types = vec![&Type::Void; call.args.len()];
                for a in &call.args {
                    values[a.parameter] = self.operand(f, a.value)?;
                    types[a.parameter] = f.ty(a.value);
                }
                return match &call.target {
                    MirCallTarget::Function { id, .. } => self.invoke(*id, &values),
                    MirCallTarget::Callable {
                        callee,
                        direct: Some(id),
                    } => {
                        let mut args = f.captures(f.values[*callee], span)?;
                        args.extend(values);
                        self.invoke(*id, &args)
                    }
                    MirCallTarget::Builtin(MirBuiltinOp::Checked(op)) => {
                        let captures = if matches!(op, BuiltinOp::Gpu(GpuOp::Tabulate(_))) {
                            f.captures(values[1], span)?
                        } else {
                            vec![]
                        };
                        self.builtin(op, &values, &types, &call.return_ty, captures)
                    }
                    _ => Err(unsupported(span)),
                };
            }
            _ => return Err(unsupported(span)),
        };
        self.typed(ty, result)
    }

    fn operand(&mut self, f: &Frame<'_>, v: ValueId) -> Result<Val> {
        match f.values[v] {
            Val::Address(id) => {
                let p = self.place(f, id)?;
                self.read_place(p, f.ty(v))
            }
            val => Ok(val),
        }
    }

    fn place(&mut self, f: &Frame<'_>, id: PlaceId) -> Result<Place> {
        let p = &f.body.places[id];
        let mut ty = &f.body.locals[p.root].ty;
        if let Some(&def) = f.descriptors.get(&p.root)
            && !f.dom.dominates(def, f.current)
        {
            return Err(unsupported(self.span));
        }
        let mut place = f.locals[p.root];
        for part in &p.projections {
            let (field, variant) = match *part {
                Projection::Index { index, .. } => {
                    (place, ty) =
                        self.index(place, ty, f.values[index].data(self.span)?, f.ty(index))?;
                    continue;
                }
                Projection::Field(i) => (i, None),
                Projection::VariantPayload { variant, field } => (field, Some(variant)),
                _ => return Err(unsupported(self.span)),
            };
            let mut indices = vec![];
            let elem = if let Some(v) = variant {
                let n = self.variant_index(ty, v)?;
                indices.push(self.m.u(n));
                super::super::layout::variant_fields(self.m.program, ty, v)[field]
            } else {
                fields(self.m.program, ty)[field]
            };
            indices.push(self.m.u(field as u32));
            place = if let Place::Storage(view, ix, offset) = place {
                let delta = if let Some(v) = variant {
                    let (base, variants) = self.sum_layout(ty);
                    let (_, items) = variants
                        .into_iter()
                        .find(|(k, _)| *k == v)
                        .ok_or_else(|| unsupported(self.span))?;
                    base + self.transfer_fields(&Type::Tuple(items))[field].1
                } else {
                    self.transfer_fields(ty)[field].1
                };
                Place::Storage(view, ix, self.offset(offset, delta)?)
            } else {
                self.access_place(place, elem, &indices)?
            };
            ty = elem;
        }
        Ok(place)
    }
    fn access_place(&mut self, p: Place, elem: &Type, indices: &[Id]) -> Result<Place> {
        let st = self.m.ty(elem, self.span)?;
        Ok(match p {
            Place::Local(ptr) => Place::Local(self.access(FUNCTION, st, ptr, indices)),
            Place::Shared(ptr) => Place::Shared(self.access(WORKGROUP, st, ptr, indices)),
            _ => return Err(unsupported(self.span)),
        })
    }
    fn index<'a>(
        &mut self,
        p: Place,
        ty: &'a Type,
        index: Id,
        index_ty: &Type,
    ) -> Result<(Place, &'a Type)>
    where
        Self: 'a,
    {
        let program = self.m.program;
        if let Some((_, [elem, dims @ ..])) = program.gpu.descriptor(ty) {
            return Ok(match self.read_place(p, ty)? {
                Val::View(view) => {
                    let i = self.narrow(index);
                    (Place::Storage(view, index, self.byte_index(i, elem)?), elem)
                }
                Val::Tile(tile) => {
                    let cols = self.m.i64(dims[1].array_length());
                    let row = self.long(Op::IMul, index, cols);
                    let start = self.widen(tile.base);
                    let base = self.long(Op::IAdd, start, row);
                    (Place::Static(Val::Row(tile, base)), ty)
                }
                Val::Row(tile, base) => (
                    Place::Shared(self.tile_ptr(elem, tile.var, base, index)?),
                    elem,
                ),
                _ => return Err(unsupported(self.span)),
            });
        }
        let elem = lanes(ty).ok_or_else(|| unsupported(self.span))?.0;
        let place = if let Place::Storage(view, ix, offset) = p {
            let i = if wide(index_ty) {
                self.narrow(index)
            } else if signed(index_ty) {
                let word = self.m.int(false, false);
                self.op(Op::Bitcast, word, &[index])
            } else {
                index
            };
            let field = self.byte_index(i, elem)?;
            Place::Storage(view, ix, self.word(Op::IAdd, offset, field))
        } else {
            self.access_place(p, elem, &[index])?
        };
        Ok((place, elem))
    }
    fn lane_id(&mut self, total: bool) -> Id {
        let coord = |s: &mut Self, builtin, axis| {
            let x = s.coord(builtin, axis);
            s.widen(x)
        };
        let nx = coord(self, 24, 0);
        let y = coord(self, if total { 24 } else { 26 }, 1);
        let mut n = self.long(Op::IMul, y, nx);
        if !total {
            let x = coord(self, 26, 0);
            n = self.long(Op::IAdd, n, x);
        }
        for axis in [1, 0] {
            let width = self.m.i64(self.shape[axis as usize].into());
            n = self.long(Op::IMul, n, width);
            if !total {
                let lane = coord(self, 27, axis);
                n = self.long(Op::IAdd, n, lane);
            }
        }
        n
    }
}

#[test]
fn static_descriptors_require_one_dominating_identity() {
    use mir::{Block, BodyOwner, Edge, Local, OriginId};
    let mut b = DeviceBody::new(
        BodyOwner::Function {
            id: FnId(0),
            name: "views".into(),
        },
        Type::Void,
        0,
    );
    let span = Span {
        file: crate::diag::FileId(0),
        start: 0,
        end: 0,
    };
    let empty = Block {
        params: vec![],
        instructions: vec![],
        terminator: Terminator::Return(None),
    };
    b.blocks.push(empty.clone());
    let arm = b.blocks.push(empty.clone());
    let join = b.blocks.push(empty);
    b.blocks[b.entry].terminator = Terminator::Branch {
        condition: ValueId(0),
        yes: Edge::goto(arm),
        no: Edge::goto(join),
    };
    b.blocks[arm].terminator = Terminator::Goto(Edge::goto(join));
    let mut p = CheckedProgram::default();
    let mut places = Vec::new();
    for kind in [GpuType::Span, GpuType::Tile, GpuType::TileRow] {
        let id = crate::checked::StructId(places.len());
        p.gpu.types.insert(id, (kind, vec![Type::Int]));
        let ty = Type::Struct(id, vec![]);
        let root = b.locals.push(Local {
            name: "d".into(),
            ty: ty.clone(),
            kind: LocalKind::Temp,
            mutable: true,
            borrowed: false,
            checked_local: None,
            origin: OriginId(0),
        });
        places.push(b.places.push(mir::Place {
            root,
            ty,
            projections: Box::new([]),
        }));
    }
    let mir = MirModule::default();
    let mut m = Module::new(&p, &mir);
    let mut emitter = Body::new(&mut m, [1, 1], span, 0);
    let mut frame = emitter.frame(&b, &[]).unwrap();
    let descriptors = |i| {
        let tile = Tile { var: 1, base: i };
        [
            Val::View(View {
                binding: i,
                writable: false,
            }),
            Val::Tile(tile),
            Val::Row(tile, i),
        ]
    };
    for ((place, value), other) in places.into_iter().zip(descriptors(2)).zip(descriptors(3)) {
        let local = b.places[place].root;
        let unbound = emitter.place(&frame, place).unwrap();
        assert!(emitter.read_place(unbound, &b.places[place].ty).is_err());
        frame.current = arm;
        frame.bind_descriptor(local, value, span).unwrap();
        assert!(emitter.place(&frame, place).is_ok());
        frame.current = join;
        assert!(emitter.place(&frame, place).is_err());
        assert!(frame.bind_descriptor(local, other, span).is_err());
    }
}
