//! Reachable CFG instantiation. An expansion frame owns the names introduced by
//! one iteration. Edges leaving the frame retain the enclosing continuation IDs.
use super::{
    Acquisition, BTreeMap, BTreeSet, Constant, FnId, GenericParams, ParamIntent, Result,
    Specializer, Type,
};
use crate::checked::{LocalId as CheckedLocal, ParameterBinder, VariantId};
use crate::mir::*;

#[derive(Default)]
struct Frame {
    subst: Vec<Type>,
    induction: BTreeMap<CheckedLocal, Constant>,
    locals: BTreeMap<LocalId, LocalId>,
    values: BTreeMap<ValueId, ValueId>,
    blocks: BTreeMap<BlockId, BlockId>,
    scheduled: BTreeSet<BlockId>,
    expansion: Option<Expansion>,
    work: Vec<BlockId>,
    opens: BTreeMap<OpenId, OpenId>,
    pending: BTreeMap<PendingExitId, PendingExitId>,
    // Keep provider targets in the frame that owns their substitutions.
    waiting: Vec<(OpenId, usize, BlockId)>,
}

struct Expansion {
    parent: Box<Frame>,
    entry: BlockId,
    inner: std::ops::Range<usize>,
    continuing: BlockId,
    merge: BlockId,
}

impl Expansion {
    fn owns(&self, b: BlockId) -> bool {
        b == self.entry || self.inner.contains(&b.index())
    }
}

// Include references without an SSA payload (notably singleton dispatches).
fn pending_blocks(input: &Body<Type, Generic>) -> BTreeMap<PendingExitId, BTreeSet<BlockId>> {
    let mut uses = BTreeMap::<_, BTreeSet<_>>::new();
    let s = &input.semantics;
    if s.comptime_loops.is_empty() || s.pending_specs.is_empty() {
        return uses;
    }
    for (bb, block) in input.blocks.iter_enumerated() {
        let mut record = |id| {
            uses.entry(id).or_default().insert(bb);
        };
        for &param in &block.params {
            if let MirTy::PendingExit(id) = input.values[param].ty {
                record(id);
            }
        }
        for inst in &block.instructions {
            match inst.kind {
                InstKind::BeginExit { spec, .. } | InstKind::ExtractPendingPayload { spec, .. } => {
                    record(spec)
                }
                InstKind::ForwardPending {
                    from_spec, to_spec, ..
                } => {
                    record(from_spec);
                    record(to_spec);
                }
                _ => (),
            }
        }
        match block.terminator {
            Terminator::OpenAccessor(id) => record(s.opens[id].pending_spec),
            Terminator::DispatchPending(id) => record(s.dispatches[id].spec),
            _ => (),
        }
    }
    uses
}

struct Instance<'s, 'p> {
    pending_blocks: BTreeMap<PendingExitId, BTreeSet<BlockId>>,
    resumed: BTreeSet<OpenId>,
    emitted: BTreeSet<BlockId>,
    sites: BTreeMap<OpenId, Vec<(BlockId, Option<BlockId>)>>,
    spec: &'s mut Specializer<'p>,
    input: &'p Body<Type, Generic>,
    out: Body<Type, Specialized>,
    frame: Frame,
    pack: Vec<LocalId>,
    src_local_ty: BTreeMap<LocalId, Type>,
    src_val_ty: BTreeMap<ValueId, Type>,
    functions: BTreeMap<ValueId, FnId>,
    addresses: BTreeMap<ValueId, PlaceId>,
    zeros: BTreeSet<ValueId>,
    // Block IDs here are in the output namespace, unique across expansions.
    exits: BTreeSet<BlockId>,
    spread: BTreeSet<ValueId>,
    block: BlockId,
    origin: OriginId,
}
impl<'p> Specializer<'p> {
    pub(super) fn instantiate(
        &mut self,
        input: &'p Body<Type, Generic>,
        owner: BodyOwner,
        subst: Vec<Type>,
        shapes: &BTreeMap<CheckedLocal, Type>,
    ) -> Result<StructuredBody<Type, Specialized>> {
        let ret = self.mono_type(&self.concrete(&input.return_ty, &subst));
        let mut out = Body::new(owner, ret, 0);
        out.source = input.source.clone();
        out.stable_key = input.stable_key.clone();
        out.scopes = input.scopes.clone();
        out.semantics.exit_sites = input.semantics.exit_sites.clone();
        out.semantics.traps = input.semantics.traps.clone();
        let mut i = Instance {
            pending_blocks: pending_blocks(input),
            resumed: BTreeSet::new(),
            emitted: BTreeSet::new(),
            sites: BTreeMap::new(),
            spec: self,
            input,
            out,
            frame: Frame {
                subst,
                ..Default::default()
            },
            pack: vec![],
            src_local_ty: BTreeMap::new(),
            src_val_ty: BTreeMap::new(),
            functions: BTreeMap::new(),
            addresses: BTreeMap::new(),
            zeros: BTreeSet::new(),
            exits: BTreeSet::new(),
            spread: input
                .semantics
                .calls
                .iter()
                .flat_map(|c| c.args.iter())
                .filter(|a| a.is_pack_spread)
                .map(|a| a.value)
                .collect(),
            block: BlockId(0),
            origin: OriginId(0),
        };
        let mut params: Vec<_> = input
            .locals
            .iter_enumerated()
            .filter_map(|(id, l)| match l.kind {
                LocalKind::Param { index, intent } => Some((index, id, l, intent)),
                _ => None,
            })
            .collect();
        params.sort_by_key(|p| p.0);
        for (index, id, l, intent) in params {
            if let BodyOwner::Function { id: fid, .. } = input.owner
                && let Some(ParameterBinder::Pack { slot, .. }) = i
                    .spec
                    .src
                    .parameter_binder(i.spec.src.functions[fid.0].params[index].span)
            {
                let Type::Tuple(elements) = i.frame.subst[slot].clone() else {
                    unreachable!()
                };
                for (offset, ty) in elements.into_iter().enumerate() {
                    let n = i.param(l, intent, ty);
                    i.out.locals[n].checked_local = Some(CheckedLocal(input.locals.len() + offset));
                    i.pack.push(n);
                }
            } else {
                let ty = l
                    .checked_local
                    .and_then(|k| shapes.get(&k))
                    .cloned()
                    .unwrap_or_else(|| i.concrete(&l.ty));
                let n = i.param(l, intent, ty);
                i.frame.locals.insert(id, n);
            }
        }
        i.out.entry = i.schedule(input.entry);
        i.run()?;
        i.finish_sites();
        Ok(StructuredBody(i.out))
    }
}
impl Instance<'_, '_> {
    fn concrete(&self, t: &Type) -> Type {
        self.spec.concrete(t, &self.frame.subst)
    }
    fn mono(&mut self, t: &Type) -> Type {
        self.spec.mono_type(&self.concrete(t))
    }
    fn param(&mut self, l: &Local<Type>, intent: ParamIntent, ty: Type) -> LocalId {
        let index = self.out.param_count;
        self.out.param_count += 1;
        let n = self.out.locals.push(Local {
            ty: self.spec.mono_type(&ty),
            kind: LocalKind::Param { index, intent },
            ..l.clone()
        });
        self.src_local_ty.insert(n, ty);
        n
    }
    fn local(&mut self, id: LocalId) -> LocalId {
        self.refined_local(id, None)
    }
    fn refined_local(&mut self, id: LocalId, refined: Option<Type>) -> LocalId {
        if let Some(&n) = self.frame.locals.get(&id) {
            return n;
        }
        let mut l = self.input.locals[id].clone();
        let ty = refined.unwrap_or_else(|| self.concrete(&l.ty));
        l.ty = self.spec.mono_type(&ty);
        // The provider may prepare storage before its activation is opened.
        if matches!(l.kind, LocalKind::ProjectionBinding { .. }) {
            l.kind = LocalKind::User;
        }
        let n = self.out.locals.push(l);
        self.src_local_ty.insert(n, ty);
        self.frame.locals.insert(id, n);
        for o in self.input.obligations.iter() {
            let kind = match o.kind {
                ObligationKind::DropLocal(x) if x == id => ObligationKind::DropLocal(n),
                ObligationKind::TaskScope(x) if x == id => ObligationKind::TaskScope(n),
                ObligationKind::GpuScope(x) if x == id => ObligationKind::GpuScope(n),
                ObligationKind::CancelContext(x) if x == id => ObligationKind::CancelContext(n),
                _ => continue,
            };
            self.out.obligations.push(Obligation {
                kind,
                scope: o.scope,
            });
        }
        n
    }
    fn variant(v: &mut VariantId, ty: &Type) {
        if let (VariantId::Enum(id, _), Type::Enum(n, _)) = (v, ty) {
            *id = *n
        }
    }
    fn place(&mut self, id: PlaceId) -> PlaceId {
        let mut p = self.input.places[id].clone();
        p.root = self.local(p.root);
        p.ty = if p.projections.is_empty() {
            self.out.locals[p.root].ty.clone()
        } else {
            self.mono(&p.ty)
        };
        for proj in &mut p.projections {
            match proj {
                PlaceProjection::Index { index, .. } => *index = self.val(*index),
                PlaceProjection::Column(_, ty) => *ty = self.mono(ty),
                _ => (),
            }
        }
        // Each nested payload belongs to the projected sum, not necessarily
        // the root (e.g. a generic enum inside an Option or a record).
        if let Some(last) = p
            .projections
            .iter()
            .rposition(|proj| matches!(proj, PlaceProjection::VariantPayload { .. }))
        {
            let mut ty = &self.out.locals[p.root].ty;
            for proj in &mut p.projections[..=last] {
                // Preserve explicit box steps; field/index/payload access also
                // permits implicit dereferencing of a loan or owning wrapper.
                while let Type::ArenaVal(t)
                | Type::Pool(crate::checked::PoolKind::PoolView, t)
                | Type::Box(t)
                | Type::Mut(t) = ty
                {
                    if matches!(ty, Type::Box(_))
                        && !matches!(
                            proj,
                            PlaceProjection::Field(_)
                                | PlaceProjection::Index { .. }
                                | PlaceProjection::VariantPayload { .. }
                        )
                    {
                        break;
                    }
                    ty = t;
                }
                ty = match proj {
                    PlaceProjection::VariantPayload { variant, field } => {
                        Self::variant(variant, ty);
                        super::variant_fields(&self.spec.out, ty, *variant)[*field]
                    }
                    PlaceProjection::Field(i) => match ty {
                        Type::Struct(id, _) => &self.spec.out.structs[id.0].fields[*i].ty,
                        Type::Tuple(ts) => &ts[*i],
                        _ => unreachable!("checked field projection"),
                    },
                    PlaceProjection::DerefBox => {
                        let Type::Box(elem) = ty else { unreachable!() };
                        elem
                    }
                    PlaceProjection::Index { .. } => match ty {
                        Type::Mask(_) => &Type::Bool,
                        Type::Simd(t, _) | Type::Deque(t) => t,
                        _ => ty
                            .element()
                            .or_else(|| self.spec.out.gpu.descriptor(ty)?.1.first())
                            .expect("indexed sum"),
                    },
                    PlaceProjection::Column(_, t) => t,
                    PlaceProjection::Region(_) | PlaceProjection::DerefPlaceRef => ty,
                };
            }
        }
        self.out.places.push(p)
    }
    fn place_src(&self, id: PlaceId) -> Type {
        let p = &self.input.places[id];
        if p.projections.is_empty()
            && let Some(root) = self.frame.locals.get(&p.root)
        {
            return self.src_local_ty[root].clone();
        }
        self.concrete(&p.ty)
    }
    fn in_parent<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        let mut expansion = self.frame.expansion.take().unwrap();
        std::mem::swap(&mut self.frame, &mut expansion.parent);
        let result = f(self);
        std::mem::swap(&mut self.frame, &mut expansion.parent);
        self.frame.expansion = Some(expansion);
        result
    }
    fn pending(&mut self, id: PendingExitId) -> PendingExitId {
        if let Some(&n) = self.frame.pending.get(&id) {
            return n;
        }
        // A discarded branch may have interned the cleanup outside this
        // iteration without ever materializing its pending type there.
        if let Some(e) = &self.frame.expansion
            && self
                .pending_blocks
                .get(&id)
                .is_some_and(|blocks| blocks.iter().any(|&b| !e.owns(b)))
        {
            let mapped = self.in_parent(|s| s.pending(id));
            self.frame.pending.insert(id, mapped);
            return mapped;
        }
        let mut spec = self.input.semantics.pending_specs[id].clone();
        for r in &mut spec.routes {
            if let Some(t) = &r.payload_ty {
                r.payload_ty = Some(self.ty(t, None).0)
            }
        }
        spec.allowed_gpu_slots = spec
            .allowed_gpu_slots
            .iter()
            .map(|l| self.local(*l))
            .collect();
        let n = self.out.semantics.pending_specs.push(spec);
        self.frame.pending.insert(id, n);
        n
    }
    fn ty(&mut self, t: &MirTy<Type>, refined: Option<Type>) -> (MirTy<Type>, Option<Type>) {
        match t {
            MirTy::PlaceRef(raw) | MirTy::Value(raw) => {
                let src = refined.unwrap_or_else(|| self.concrete(raw));
                let mono = self.spec.mono_type(&src);
                (
                    if matches!(t, MirTy::PlaceRef(_)) {
                        MirTy::PlaceRef(mono)
                    } else {
                        MirTy::Value(mono)
                    },
                    Some(src),
                )
            }
            MirTy::PendingExit(id) => (MirTy::PendingExit(self.pending(*id)), None),
            MirTy::SiteTag(id) => (MirTy::SiteTag(self.activation(*id)), None),
            MirTy::GpuScopeSlot => (MirTy::GpuScopeSlot, None),
        }
    }
    fn val(&self, id: ValueId) -> ValueId {
        self.frame.values[&id]
    }
    pub(super) fn src(&self, id: ValueId) -> Type {
        self.src_val_ty[&id].clone()
    }
    fn fresh(&mut self) -> BlockId {
        self.out.blocks.push(Block {
            params: vec![],
            instructions: vec![],
            terminator: Terminator::Unreachable,
        })
    }
    fn reserve(&mut self, b: BlockId) -> BlockId {
        self.map_block(b, false)
    }
    fn schedule(&mut self, b: BlockId) -> BlockId {
        self.map_block(b, true)
    }
    // Reservations and actual transfers must resolve through the same owner.
    // In particular, a labeled transfer may skip several expansion frames.
    fn map_block(&mut self, b: BlockId, schedule: bool) -> BlockId {
        let mut frame = &mut self.frame;
        while let Some(e) = &mut frame.expansion {
            if b == e.continuing || b == e.merge {
                let mapped = frame.blocks[&b];
                if schedule {
                    self.exits.insert(mapped);
                }
                return mapped;
            }
            if e.owns(b) {
                break;
            }
            frame = &mut e.parent;
        }
        if schedule && frame.scheduled.insert(b) {
            frame.work.push(b);
        }
        *frame.blocks.entry(b).or_insert_with(|| {
            self.out.blocks.push(Block {
                params: vec![],
                instructions: vec![],
                terminator: Terminator::Unreachable,
            })
        })
    }
    fn edge(&mut self, e: &mut Edge) {
        e.target = self.schedule(e.target);
        for a in &mut e.arguments {
            *a = self.val(*a)
        }
    }
    fn tree(&mut self) -> &mut RegionTree {
        let Structure::Structured(t) = &mut self.out.structure else {
            unreachable!()
        };
        t
    }
    fn run(&mut self) -> Result<()> {
        loop {
            self.drain_blocks()?;
            if self.frame.waiting.is_empty() {
                return Ok(());
            }
            // The shared caller may live outside several provider loops.
            // Keep this iteration alive until its caller's reachability is known.
            if self
                .frame
                .waiting
                .iter()
                .any(|(id, ..)| !self.resumed.contains(id))
            {
                self.drain_callers()?;
            }
            for (open, index, target) in std::mem::take(&mut self.frame.waiting) {
                if self.resumed.contains(&open) {
                    let mapped = self.schedule(target);
                    self.sites.get_mut(&open).unwrap()[index].1 = Some(mapped);
                } else {
                    self.frame.waiting.push((open, index, target));
                }
            }
            if self.frame.work.is_empty() {
                return Ok(());
            }
        }
    }
    fn drain_callers(&mut self) -> Result<()> {
        if self.frame.expansion.is_some() {
            self.in_parent(|s| {
                if !s.frame.work.is_empty() {
                    s.run()?;
                }
                s.drain_callers()
            })?;
        }
        Ok(())
    }
    fn drain_blocks(&mut self) -> Result<()> {
        let input = self.input;
        let Structure::Structured(tree) = &input.structure else {
            unreachable!()
        };
        'blocks: while let Some(old) = self.frame.work.pop() {
            let b = self.frame.blocks[&old];
            assert!(self.emitted.insert(b), "duplicate MIR block {b:?}");
            self.block = b;
            let block = &input.blocks[old];
            if tree.cleanup_entries.contains(&old) {
                self.tree().cleanup_entries.insert(b);
            }
            for &v in &block.params {
                let def = &input.values[v];
                if matches!(def.ty, MirTy::SiteTag(_)) {
                    continue;
                }
                let (ty, src) = self.ty(&def.ty, None);
                let kind = ValueKind::BlockParam {
                    block: b,
                    index: self.out.blocks[b].params.len() as u32,
                };
                let n = self.out.values.push(ValueDef {
                    ty,
                    kind,
                    origin: def.origin,
                });
                self.out.blocks[b].params.push(n);
                self.frame.values.insert(v, n);
                if let Some(t) = src {
                    self.src_val_ty.insert(n, t);
                }
            }
            for inst in &block.instructions {
                self.origin = inst.origin;
                if inst
                    .result
                    .is_some_and(|v| matches!(input.values[v].ty, MirTy::SiteTag(_)))
                {
                    continue;
                }
                if self.instruction(inst)?.is_break() {
                    continue 'blocks;
                }
            }
            if let Some(region) = tree.markers.get(&old) {
                let marker = match *region {
                    Region::Loop {
                        bound: LoopBound::Comptime(id),
                        ..
                    } => {
                        self.expand(
                            &input.semantics.comptime_loops[id],
                            tree.iteration_blocks[&id].clone(),
                        )?;
                        continue;
                    }
                    Region::Loop {
                        continuing,
                        merge,
                        bound,
                    } => Some(Region::Loop {
                        continuing: self.reserve(continuing),
                        merge: self.reserve(merge),
                        bound,
                    }),
                    Region::Selection { .. }
                        if matches!(block.terminator, Terminator::ComptimeBranch(_)) =>
                    {
                        None
                    }
                    Region::Selection { merge } => Some(Region::Selection {
                        merge: self.reserve(merge),
                    }),
                };
                if let Some(m) = marker {
                    self.tree().markers.insert(b, m);
                }
            }
            let term = self.terminator(block.terminator.clone())?;
            self.out.blocks[b].terminator = term;
        }
        Ok(())
    }
    fn scalar(&self, e: &MirComptimeExpr) -> Result<Constant> {
        self.spec
            .src
            .eval_scalar_with_locals(&e.0, &self.frame.subst, &self.frame.induction)
    }
    fn expand(&mut self, plan: &ComptimeLoopPlan, inner: std::ops::Range<usize>) -> Result<()> {
        let (entry, continuing, merge, start, count) = match plan {
            ComptimeLoopPlan::Range {
                start,
                end,
                body_entry,
                continuing,
                merge,
                span,
                ..
            } => {
                let (Constant::Integer(a), Constant::Integer(b)) =
                    (self.scalar(start)?, self.scalar(end)?)
                else {
                    unreachable!()
                };
                (
                    *body_entry,
                    *continuing,
                    *merge,
                    a,
                    self.spec
                        .reserve_iterations(usize::try_from((b - a).max(0)).ok(), *span)?,
                )
            }
            ComptimeLoopPlan::Pack {
                body_entry,
                continuing,
                merge,
                span,
                ..
            } => (
                *body_entry,
                *continuing,
                *merge,
                0,
                self.spec.reserve_iterations(Some(self.pack.len()), *span)?,
            ),
        };
        let after = self.reserve(merge);
        let mut current = self.block;
        // Only actual edges to a boundary advance an iteration or reach the
        // merge. Reserving a block for a region marker is not an edge.
        for index in 0..count {
            let parent = Box::new(std::mem::take(&mut self.frame));
            self.frame = Frame {
                subst: parent.subst.clone(),
                induction: parent.induction.clone(),
                locals: parent.locals.clone(),
                values: parent.values.clone(),
                opens: parent.opens.clone(),
                expansion: Some(Expansion {
                    parent,
                    entry,
                    inner: inner.clone(),
                    continuing,
                    merge,
                }),
                ..Frame::default()
            };
            self.frame.blocks.insert(merge, after);
            let next = if index + 1 == count {
                after
            } else {
                self.fresh()
            };
            self.tree().expanded.insert(current, (next, after));
            self.frame.blocks.insert(continuing, next);
            self.block = current;
            match plan {
                ComptimeLoopPlan::Range {
                    checked_induction,
                    mir_induction,
                    ..
                } => {
                    let value = start + index as i128;
                    if let Some(id) = checked_induction {
                        self.frame.induction.insert(*id, Constant::Integer(value));
                    }
                    if let Some(id) = mir_induction {
                        let root = self.local(*id);
                        let p = self.root(root);
                        let c = self.out.semantics.constants.push(MirConstant {
                            value: MirConstantValue::Int(value),
                            ty: Type::Int,
                        });
                        let v =
                            self.emit(InstKind::Constant(c), MirTy::Value(Type::Int), Type::Int);
                        self.store(p, v);
                    }
                }
                ComptimeLoopPlan::Pack {
                    witness_slot,
                    binding,
                    inner_locals,
                    ..
                } => {
                    let local = self.pack[index];
                    self.frame.subst[*witness_slot] = self.src_local_ty[&local].clone();
                    if let Some(id) = binding {
                        self.frame.locals.insert(*id, local);
                    }
                    for id in inner_locals {
                        self.frame.locals.remove(id);
                    }
                }
            }
            let first = self.schedule(entry);
            self.out.blocks[current].terminator = Terminator::Goto(Edge::goto(first));
            self.run()?;
            self.frame = *self.frame.expansion.take().unwrap().parent;
            if next == after || !self.exits.remove(&next) {
                break;
            }
            current = next;
        }
        if count == 0 {
            self.out.blocks[current].terminator = Terminator::Goto(Edge::goto(after));
        }
        if count == 0 || self.exits.remove(&after) {
            self.schedule(merge);
        }
        Ok(())
    }
}
mod calls;
mod control;
mod instructions;
