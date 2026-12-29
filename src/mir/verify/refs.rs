//! Validate even orphaned plans. Nothing here indexes by an unchecked ID.
use super::{VerifyErrorKind, inst_uses, term_uses};
use crate::mir::*;

type Failure = (VerifyErrorKind, String);
fn check<I: Idx, T>(arena: &IndexVec<I, T>, id: I) -> Result<(), Failure> {
    if arena.get(id).is_some() {
        Ok(())
    } else {
        Err((
            VerifyErrorKind::MissingSemanticPlan,
            format!("out of bounds: {id:?}"),
        ))
    }
}

fn unresolved(t: &Type) -> bool {
    match t {
        Type::Param(_)
        | Type::AssocProj { .. }
        | Type::Opaque(..)
        | Type::Const(_)
        | Type::Closure(_)
        | Type::Callable(_) => true,
        Type::Box(t) if matches!(**t, Type::Callable(_)) => t.any_child(unresolved),
        Type::Index(n) | Type::Mask(n) => n.as_const_integer().is_none(),
        Type::Array { elem, len } | Type::Simd(elem, len) => {
            unresolved(elem) || len.as_const_integer().is_none()
        }
        _ => t.any_child(unresolved),
    }
}

fn unresolved_builtin(op: &MirBuiltinOp) -> bool {
    use crate::checked::{BuiltinOp as B, ReorderOp, gpu::GpuOp};
    match op {
        MirBuiltinOp::GpuSubmit { types, .. } => !types.is_empty(),
        MirBuiltinOp::MapEntryFactory { dispatch, .. } => dispatch.is_none(),
        MirBuiltinOp::Checked(B::Raw(crate::checked::RawOp::Offset(ty))) => unresolved(ty),
        MirBuiltinOp::Checked(B::Print { sink, write, .. }) => {
            write.is_none() || sink.as_ref().is_none_or(unresolved)
        }
        MirBuiltinOp::Checked(
            B::GpuSubmit(..)
            | B::DisplayScalar(None)
            | B::WriteSink(None)
            | B::Traverse { visit: None, .. }
            | B::HashTableEqual(None)
            | B::Set(_, None)
            | B::Map(_, None)
            | B::SequenceReorder(ReorderOp::Sort(_, None))
            | B::SimdPreferredWidth(None)
            | B::Gpu(GpuOp::Download | GpuOp::Submit(_) | GpuOp::Tabulate(None)),
        ) => true,
        _ => false,
    }
}

pub(super) fn validate<T: Clone, P: Phase>(
    b: &Body<T, P>,
    env: &impl MirTypeEnv<Ty = T>,
) -> Result<(), Failure> {
    let s = &b.semantics;
    let origin = |id| check(&b.source.spans, id);
    let value = |id| check(&b.values, id);
    let local = |id| check(&b.locals, id);
    let block = |id| check(&b.blocks, id);
    let open =
        |id| check(&s.opens, id).map_err(|(_, msg)| (VerifyErrorKind::ActivationAffinity, msg));
    let edge = |e: &Edge| {
        block(e.target)?;
        e.arguments.iter().copied().try_for_each(value)
    };
    let ty = |t: &MirTy<T>| match t {
        MirTy::PendingExit(id) => check(&s.pending_specs, *id),
        MirTy::SiteTag(id) => open(*id),
        _ => Ok(()),
    };
    let unspecialized = |what: &str| {
        (
            VerifyErrorKind::TypeMismatch,
            format!("{what} in specialized MIR"),
        )
    };
    if P::IS_SPECIALIZED {
        let generic = |t: &T| unresolved(env.checked_type(t));
        let symbolic =
            |t: &MirTy<T>| matches!(t, MirTy::Value(t) | MirTy::PlaceRef(t) if generic(t));
        if generic(&b.return_ty)
            || b.locals.iter().any(|l| generic(&l.ty))
            || b.values.iter().any(|v| symbolic(&v.ty))
            || b.places.iter().any(|p| {
                generic(&p.ty)
                    || p.projections
                        .iter()
                        .any(|proj| matches!(proj, PlaceProjection::Column(_, t) if generic(t)))
            })
            || s.constants.iter().any(|c| generic(&c.ty))
            || s.environments.iter().any(|e| generic(&e.env_ty))
            || s.pending_specs
                .iter()
                .flat_map(|s| &s.routes)
                .any(|r| r.payload_ty.as_ref().is_some_and(symbolic))
        {
            return Err(unspecialized("unresolved type"));
        }
        if s.constants.iter().any(|c| matches!(&c.value, MirConstantValue::FunctionAddress { type_args, .. } if !type_args.is_empty())) {
            return Err(unspecialized("generic function address"));
        }
        if s.calls.iter().any(|c| {
            generic(&c.return_ty)
                || match &c.target {
                    MirCallTarget::TraitMethod { .. } => true,
                    MirCallTarget::Function { type_args, .. } => !type_args.is_empty(),
                    MirCallTarget::Builtin(op) => unresolved_builtin(op),
                    MirCallTarget::DynMethod { params, .. } => {
                        params.iter().any(|(_, t)| generic(t))
                    }
                    _ => false,
                }
        }) {
            return Err(unspecialized("unresolved call"));
        }
        if !s.comptime_branches.is_empty() || !s.comptime_loops.is_empty() {
            return Err(unspecialized("comptime plan"));
        }
        if s.constants.iter().any(|c| {
            matches!(
                c.value,
                MirConstantValue::ConstParam(_) | MirConstantValue::ConstExpr(_)
            )
        }) {
            return Err(unspecialized("symbolic constant"));
        }
    }
    for p in s.comptime_branches.iter() {
        edge(&p.yes)?;
        edge(&p.no)?;
    }
    for p in s.comptime_loops.iter() {
        let (entry, cont, end) = match p {
            ComptimeLoopPlan::Range {
                mir_induction,
                body_entry,
                continuing,
                merge,
                ..
            } => {
                if let Some(i) = mir_induction {
                    local(*i)?;
                }
                (body_entry, continuing, merge)
            }
            ComptimeLoopPlan::Pack {
                binding,
                inner_locals,
                body_entry,
                continuing,
                merge,
                ..
            } => {
                if let Some(i) = binding {
                    local(*i)?;
                }
                for i in inner_locals {
                    local(*i)?;
                }
                (body_entry, continuing, merge)
            }
        };
        block(*entry)?;
        block(*cont)?;
        block(*end)?;
    }
    block(b.entry)?;
    let mut params = BTreeSet::new();
    for l in b.locals.iter() {
        origin(l.origin)?;
        if let LocalKind::Param { index, .. } = l.kind
            && (index >= b.param_count || !params.insert(index))
        {
            return Err((
                VerifyErrorKind::InvalidCfg,
                "duplicate or invalid parameter index".into(),
            ));
        }
        if let LocalKind::ProjectionBinding { activation } = l.kind {
            open(activation)?
        }
    }
    for p in b.places.iter() {
        local(p.root)?;
        for proj in &p.projections {
            if let PlaceProjection::Index { index, .. } = proj {
                value(*index)?
            }
        }
    }
    for scope in b.scopes.iter() {
        origin(scope.origin)?;
        if let Some(id) = scope.parent {
            check(&b.scopes, id)?
        }
    }
    for o in b.obligations.iter() {
        check(&b.scopes, o.scope)?;
        match o.kind {
            ObligationKind::AccessorActivation(id) => open(id)?,
            ObligationKind::DropLocal(id)
            | ObligationKind::TaskScope(id)
            | ObligationKind::GpuScope(id)
            | ObligationKind::CancelContext(id) => local(id)?,
        }
    }
    if let Structure::Structured(tree) = &b.structure {
        for (&id, range) in &tree.iteration_blocks {
            check(&s.comptime_loops, id)?;
            if range.start > range.end || range.end > b.blocks.len() {
                return Err((
                    VerifyErrorKind::StructuredRegionViolation,
                    "invalid iteration block range".into(),
                ));
            }
        }
        for (&h, &(next, merge)) in &tree.expanded {
            block(h)?;
            block(next)?;
            block(merge)?;
        }
        for &id in &tree.cleanup_entries {
            block(id)?;
        }
        for (&h, r) in &tree.markers {
            block(h)?;
            match *r {
                Region::Selection { merge } => block(merge)?,
                Region::Loop {
                    merge,
                    continuing,
                    bound,
                } => {
                    if let LoopBound::Comptime(id) = bound {
                        if P::IS_SPECIALIZED {
                            return Err(unspecialized("comptime loop"));
                        }
                        check(&s.comptime_loops, id)?;
                        if !tree.iteration_blocks.contains_key(&id) {
                            return Err((
                                VerifyErrorKind::StructuredRegionViolation,
                                "missing iteration block range".into(),
                            ));
                        }
                        let (ComptimeLoopPlan::Range {
                            body_entry,
                            continuing: c,
                            merge: m,
                            ..
                        }
                        | ComptimeLoopPlan::Pack {
                            body_entry,
                            continuing: c,
                            merge: m,
                            ..
                        }) = &s.comptime_loops[id];
                        if (*c, *m) != (continuing, merge)
                            || !matches!(&b.blocks[h].terminator,Terminator::Branch{yes,no,..} if yes.target==*body_entry && no.target==merge)
                        {
                            return Err((
                                VerifyErrorKind::StructuredRegionViolation,
                                "comptime loop plan disagrees with CFG".into(),
                            ));
                        }
                    }
                    block(merge)?;
                    block(continuing)?
                }
            }
        }
    }
    for p in s.accesses.iter() {
        check(&b.places, p.place)?
    }
    for p in s.stores.iter() {
        value(p.value)?;
        match p.target {
            StoreTarget::Place(id) => check(&b.places, id)?,
            StoreTarget::Address(v) => value(v)?,
        }
    }
    for p in s.calls.iter() {
        if P::IS_SPECIALIZED {
            if matches!(
                p.target,
                MirCallTarget::Erase(ErasureKind::Concrete(_) | ErasureKind::Callable(_))
            ) {
                return Err(unspecialized("generic erasure"));
            }
            if p.args.iter().any(|a| a.is_pack_spread) {
                return Err(unspecialized("pack spread"));
            }
        }
        for a in &p.args {
            value(a.value)?
        }
        match p.target {
            MirCallTarget::Callable { callee, .. } => value(callee)?,
            MirCallTarget::Builtin(
                MirBuiltinOp::GpuDownload { registrar } | MirBuiltinOp::GpuSubmit { registrar, .. },
            ) => local(registrar)?,
            _ => {}
        }
    }
    for p in s.environments.iter() {
        for c in &p.captures {
            value(c.value)?
        }
    }
    for p in s.exit_sites.iter() {
        origin(p.origin)?
    }
    for p in s.checked_ops.iter() {
        origin(p.origin)?;
        p.operands.iter().copied().try_for_each(value)?
    }
    for p in s.traps.iter() {
        origin(p.origin)?
    }
    for p in s.pending_specs.iter() {
        if p.routes.is_empty() {
            return Err((
                VerifyErrorKind::PendingExitViolation,
                "empty pending spec".into(),
            ));
        }
        for r in &p.routes {
            if let Some(t) = &r.payload_ty {
                ty(t)?
            }
        }
        for &slot in &p.allowed_gpu_slots {
            local(slot)?;
            if !matches!(b.locals[slot].kind, LocalKind::GpuRegistrar { .. }) {
                return Err((
                    VerifyErrorKind::DrainViolation,
                    "invalid allowed GPU slot".into(),
                ));
            }
        }
    }
    for p in s.opens.iter() {
        if P::IS_SPECIALIZED && (!p.type_args.is_empty() || !p.callable_args.is_empty()) {
            return Err(unspecialized("accessor witnesses"));
        }
        for &(_, v) in &p.callable_args {
            value(v)?;
        }
        local(p.binding)?;
        check(&s.pending_specs, p.pending_spec)?;
        edge(&p.provider_entry)?
    }
    for p in s.yields.iter() {
        open(p.activation)?;
        value(p.address)?;
        edge(&p.caller_body)?
    }
    for p in s.resumes.iter() {
        open(p.activation)?;
        p.pending
            .into_iter()
            .chain(p.site_tag)
            .try_for_each(value)?;
        for t in &p.targets {
            edge(&t.edge)?
        }
    }
    for p in s.dispatches.iter() {
        check(&s.pending_specs, p.spec)?;
        p.pending.into_iter().try_for_each(value)?;
        for a in &p.arms {
            if a.route_index as usize >= s.pending_specs[p.spec].routes.len() {
                return Err((
                    VerifyErrorKind::PendingExitViolation,
                    "dispatch route out of bounds".into(),
                ));
            }
            edge(&a.edge)?
        }
    }
    let mut ids = BTreeMap::new();
    for (bb, blk) in b.blocks.iter_enumerated() {
        blk.params.iter().copied().try_for_each(value)?;
        for inst in &blk.instructions {
            origin(inst.origin)?;
            if inst.id.0 >= b.next_inst || ids.insert(inst.id, (bb, inst.result)).is_some() {
                return Err((
                    VerifyErrorKind::SsaViolation,
                    format!("invalid instruction ID {:?}", inst.id),
                ));
            }
            inst.result.into_iter().try_for_each(value)?;
            inst_uses(b, &inst.kind).into_iter().try_for_each(value)?;
            match inst.kind {
                InstKind::Aggregate(AggregateKind::Repeat(RepeatLen::Symbolic(_)), _)
                    if P::IS_SPECIALIZED =>
                {
                    return Err(unspecialized("symbolic repeat"));
                }
                InstKind::Constant(i) => check(&s.constants, i)?,
                InstKind::Acquire(i) => check(&s.accesses, i)?,
                InstKind::Store(i) => check(&s.stores, i)?,
                InstKind::Call(i) => check(&s.calls, i)?,
                InstKind::MakeEnvironment(i) => check(&s.environments, i)?,
                InstKind::AddressOf(i)
                | InstKind::MakeSpan { place: i, .. }
                | InstKind::LoadIndex { base: i, .. } => check(&b.places, i)?,
                InstKind::BeginExit { site, spec, .. } => {
                    check(&s.exit_sites, site)?;
                    check(&s.pending_specs, spec)?
                }
                InstKind::PrepareCrossing { scope, .. } => local(scope)?,
                InstKind::ForwardPending {
                    from_spec, to_spec, ..
                } => {
                    check(&s.pending_specs, from_spec)?;
                    check(&s.pending_specs, to_spec)?
                }
                InstKind::ExtractPendingPayload { spec, .. } => check(&s.pending_specs, spec)?,
                InstKind::Effect(ref op) => match *op {
                    ObligationOp::EnterScope { registrar, .. }
                    | ObligationOp::CancelScope { registrar }
                    | ObligationOp::DrainScope { registrar } => local(registrar)?,
                    ObligationOp::InitGpuScope { slot }
                    | ObligationOp::DrainGpu { slot, .. }
                    | ObligationOp::EnterCancelContext { slot, .. }
                    | ObligationOp::ExitCancelContext { slot } => local(slot)?,
                    ObligationOp::StorageDead { local: id }
                    | ObligationOp::DropLocal { local: id } => local(id)?,
                    ObligationOp::EndProjection {
                        activation,
                        binding,
                    } => {
                        open(activation)?;
                        local(binding)?
                    }
                    ObligationOp::ProtectPlace { place, site } => {
                        check(&b.places, place)?;
                        check(&s.exit_sites, site)?
                    }
                    ObligationOp::DropValue { .. } | ObligationOp::ReportError { .. } => {}
                },
                InstKind::PresentAddress { activation, .. } => open(activation)?,
                InstKind::Unary(..)
                | InstKind::Binary(..)
                | InstKind::Aggregate(..)
                | InstKind::Project { .. }
                | InstKind::Spawn { .. }
                | InstKind::JoinTask(_)
                | InstKind::IsVariant { .. }
                | InstKind::VariantField { .. }
                | InstKind::StoreIndex { .. }
                | InstKind::Device(_) => {}
            }
        }
        match blk.terminator {
            Terminator::ComptimeBranch(id) => {
                if P::IS_SPECIALIZED {
                    return Err(unspecialized("comptime branch"));
                }
                check(&s.comptime_branches, id)?;
            }
            Terminator::Checked { operation, .. } => check(&s.checked_ops, operation)?,
            Terminator::OpenAccessor(id) => open(id)?,
            Terminator::AccessorYield(id) => check(&s.yields, id)?,
            Terminator::Resume(id) => check(&s.resumes, id)?,
            Terminator::DispatchPending(id) => check(&s.dispatches, id)?,
            Terminator::Trap(id) => check(&s.traps, id)?,
            Terminator::Branch { .. }
            | Terminator::SwitchVariant { .. }
            | Terminator::Goto(_)
            | Terminator::Return(_)
            | Terminator::Unreachable => {}
        }
        term_uses(b, &blk.terminator)
            .into_iter()
            .try_for_each(value)?;
        for e in blk.terminator.edges(s) {
            edge(e)?
        }
    }
    for (v, d) in b.values.iter_enumerated() {
        origin(d.origin)?;
        ty(&d.ty)?;
        let valid = match d.kind {
            ValueKind::Inst { block, inst } => ids.get(&inst) == Some(&(block, Some(v))),
            ValueKind::BlockParam { block: bb, index } => {
                b.blocks.get(bb).and_then(|x| x.params.get(index as usize)) == Some(&v)
            }
        };
        if !valid {
            return Err((
                VerifyErrorKind::SsaViolation,
                format!("invalid definition for {v:?}"),
            ));
        }
    }
    Ok(())
}
