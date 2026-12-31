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
    let sites = &s.provenance;
    for &id in sites.assignments.keys() {
        check(&s.stores, id)?;
    }
    for &id in sites.opens.keys() {
        open(id)?;
    }
    for &id in sites.barrier_receivers.values() {
        value(id)?;
    }
    for &id in &sites.range_steps {
        value(id)?;
    }
    for &id in sites.branches.keys().chain(sites.transfers.keys()) {
        block(id)?;
    }
    for (&header, site) in &sites.loops {
        block(header)?;
        block(site.entry)?;
        if let Some(id) = site.binding {
            local(id)?;
        }
        if let Some(id) = site.source {
            check(&b.places, id)?;
        }
    }
    let ty = |t: &MirTy<T>| match t {
        MirTy::PendingExit(id) => check(&s.pending_specs, *id),
        MirTy::SiteTag(_) if !P::IS_SPECIALIZED => Err((
            VerifyErrorKind::ActivationAffinity,
            "site tag in generic MIR".into(),
        )),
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
        if let LocalKind::SiteTag { activation } = l.kind {
            if !P::IS_SPECIALIZED || env.checked_type(&l.ty) != &Type::I32 {
                return Err((
                    VerifyErrorKind::TypeMismatch,
                    "invalid selector storage".into(),
                ));
            }
            open(activation)?;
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
    for &id in &s.tentative_stores {
        check(&s.stores, id)?;
        let plan = &s.stores[id];
        if !matches!(plan.target, StoreTarget::Place(p) if b.places[p].projections.is_empty())
            || plan.op.is_some()
            || plan.partial_init
        {
            return Err((
                VerifyErrorKind::TypeMismatch,
                "invalid tentative pattern store".into(),
            ));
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
            value(c.value)?;
            if c.share_readiness
                && (c.acquisition != crate::checked::Acquisition::Mut
                    || c.intent != crate::checked::ParamIntent::Mut
                    || !matches!(b.values[c.value].ty, MirTy::PlaceRef(_)))
            {
                return Err((
                    VerifyErrorKind::TypeMismatch,
                    "visitor owner requires an exclusive address".into(),
                ));
            }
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
    if let Some(provider) = &s.provider {
        if P::IS_SPECIALIZED {
            return Err(unspecialized("standalone accessor"));
        }
        check(&s.pending_specs, provider.pending_spec)?;
        if !s.pending_specs[provider.pending_spec]
            .routes
            .iter()
            .map(|r| r.route)
            .eq([PendingRoute::Miss, PendingRoute::Normal])
        {
            return Err((
                VerifyErrorKind::ActivationAffinity,
                "invalid symbolic provider routes".into(),
            ));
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
        match &p.target {
            OpenTarget::Call {
                receiver,
                args,
                hit,
                finish,
            } if !P::IS_SPECIALIZED => {
                value(*receiver)?;
                if p.callable_args.iter().any(|a| !args.contains(a)) {
                    return Err((
                        VerifyErrorKind::ActivationAffinity,
                        "invalid callable argument witness".into(),
                    ));
                }
                for &(_, v) in args {
                    value(v)?;
                }
                edge(hit)?;
                edge(finish)?;
            }
            OpenTarget::Inlined(entry) if P::IS_SPECIALIZED => edge(entry)?,
            _ => {
                return Err((
                    VerifyErrorKind::ActivationAffinity,
                    "wrong accessor phase".into(),
                ));
            }
        }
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
                InstKind::Effect(ref op) if P::IS_SPECIALIZED && op.analysis_only() => {
                    return Err(unspecialized("analysis-only effect"));
                }
                InstKind::Effect(ref op) => match *op {
                    ObligationOp::EnterScope { registrar, .. }
                    | ObligationOp::CancelScope { registrar }
                    | ObligationOp::DrainScope { registrar } => local(registrar)?,
                    ObligationOp::InitGpuScope { slot }
                    | ObligationOp::DrainGpu { slot, .. }
                    | ObligationOp::EnterCancelContext { slot, .. }
                    | ObligationOp::ExitCancelContext { slot } => local(slot)?,
                    ObligationOp::IterationInvariant { entry } => check(&b.blocks, entry)?,
                    ObligationOp::BindProjection {
                        activation,
                        binding,
                        receiver,
                        ref collection,
                    } => {
                        open(activation)?;
                        local(binding)?;
                        value(receiver)?;
                        if let Some((place, _)) = collection {
                            check(&b.places, *place)?;
                        }
                    }
                    ObligationOp::BindAlias {
                        local: id, source, ..
                    } => {
                        local(id)?;
                        value(source)?;
                    }
                    ObligationOp::EndStep { receiver, .. } => value(receiver)?,
                    ObligationOp::LiveUses(ref values) => {
                        values.iter().copied().try_for_each(value)?
                    }
                    ObligationOp::StorageDead { local: id }
                    | ObligationOp::DropLocal { local: id } => local(id)?,
                    ObligationOp::EndProjection {
                        activation,
                        binding,
                    } => {
                        open(activation)?;
                        local(binding)?
                    }
                    ObligationOp::DropValue { .. } | ObligationOp::ReportError { .. } => {}
                },
                InstKind::PresentAddress { activation, .. } => match activation {
                    Some(id) if P::IS_SPECIALIZED => open(id)?,
                    None if s.provider.is_some() => (),
                    _ => {
                        return Err((
                            VerifyErrorKind::ActivationAffinity,
                            "invalid present address".into(),
                        ));
                    }
                },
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
            Terminator::Return(_) if s.provider.is_some() => {
                return Err((
                    VerifyErrorKind::ActivationAffinity,
                    "provider return bypasses completion".into(),
                ));
            }
            Terminator::Yield { .. } | Terminator::Complete { .. } => {
                if s.provider.is_none() {
                    return Err((
                        VerifyErrorKind::ActivationAffinity,
                        "missing provider".into(),
                    ));
                }
            }
            Terminator::AccessorYield(id) => {
                if !P::IS_SPECIALIZED {
                    return Err((
                        VerifyErrorKind::ActivationAffinity,
                        "inlined yield in generic MIR".into(),
                    ));
                }
                check(&s.yields, id)?;
            }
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
    if let Some(facts) = s.ownership.as_deref() {
        if P::IS_SPECIALIZED {
            return Err((
                VerifyErrorKind::MissingSemanticPlan,
                "ownership inputs survived specialization".into(),
            ));
        }
        let invalid = || {
            (
                VerifyErrorKind::MissingSemanticPlan,
                "invalid ownership reference".into(),
            )
        };
        for id in facts
            .inspected_instructions
            .keys()
            .chain(facts.stores.keys())
        {
            ids.get(id).ok_or_else(invalid)?;
        }
        for &v in facts
            .expressions
            .keys()
            .chain(facts.inspected.keys())
            .chain(facts.guarded.iter())
            .chain(facts.snapshots.iter())
            .chain(facts.spawns.keys())
        {
            value(v)?;
        }
        for (&id, &l) in &facts.drop_uses {
            ids.get(&id).ok_or_else(invalid)?;
            local(l)?;
        }
        for expr in facts
            .inspected
            .values()
            .flatten()
            .chain(facts.inspected_instructions.values())
        {
            facts.templates.get(expr).ok_or_else(invalid)?;
        }
        for &l in &facts.writeback_outputs {
            local(l)?;
        }
        for (&v, a) in &facts.accesses {
            value(v)?;
            local(a.root)?;
        }
        for (&(bb, pos), pins) in &facts.index_pins {
            block(bb)?;
            if pos > b.blocks[bb].instructions.len() {
                return Err(invalid());
            }
            for (g, index) in pins {
                local(g.root)?;
                value(*index)?;
            }
        }
        for (&v, flow) in &facts.flows {
            value(v)?;
            if let Some(r) = &flow.refinement {
                value(r.source)?;
                if let Some((root, _)) = r.place {
                    local(root)?;
                }
            }
            for (_, src, _) in &flow.inputs {
                value(*src)?;
            }
        }
        for (&v, read) in &facts.indices {
            value(v)?;
            check(&b.places, read.base)?;
            if let Some(src) = read.source {
                value(src)?;
            }
        }
        for (&bb, (_, payload, _)) in &facts.exits {
            block(bb)?;
            if let Some(v) = payload {
                value(*v)?;
            }
        }
        for (&(bb, edge), rs) in &facts.refinements {
            block(bb)?;
            if edge >= b.blocks[bb].terminator.edges(s).len() {
                return Err(invalid());
            }
            for r in rs {
                value(r.source)?;
                if let Some((l, _)) = &r.place {
                    local(*l)?;
                }
            }
        }
        for a in facts.stores.values() {
            local(a.root)?;
            value(a.value)?;
            if let Some(v) = a.replaced {
                value(v)?;
            }
        }
        for &id in facts.calls.keys() {
            check(&s.calls, id)?;
        }
        for &id in facts.environments.keys() {
            check(&s.environments, id)?;
        }
        for &id in facts.projections.keys() {
            open(id)?;
        }
        let transfers = |ts: &[semantics::Transfer]| -> Result<(), Failure> {
            for t in ts {
                match t.source {
                    semantics::Source::Value(v) => value(v)?,
                    semantics::Source::Local(l) => local(l)?,
                }
                if let Some((root, _)) = &t.place {
                    local(*root)?;
                }
            }
            Ok(())
        };
        for op in facts
            .calls
            .values()
            .chain(facts.projections.values())
            .chain(facts.environments.values().map(|e| &e.captures))
        {
            for req in &op.requirements {
                value(req.argument)?;
                transfers(&req.allowed)?;
            }
            for w in op.writebacks.iter().chain(&op.release_writebacks) {
                value(w.argument)?;
                if let Some((l, _)) = &w.place {
                    local(*l)?;
                }
                transfers(&w.incoming)?;
            }
            for (v, _) in &op.element_writes {
                value(*v)?;
            }
            for m in &op.visit_moves {
                local(m.root)?;
            }
            for (slot, m) in &op.visit_holes {
                local(*slot)?;
                local(m.root)?;
            }
            for (l, v, ts) in &op.visit_result {
                local(*l)?;
                value(*v)?;
                transfers(ts)?;
            }
            transfers(&op.result_transfers)?;
            if let Some((v, _)) = op.split {
                value(v)?;
            }
            if let Some(v) = op.gpu_wait {
                value(v)?;
            }
            if let Some(inputs) = &op.gpu_admit {
                inputs.iter().copied().try_for_each(value)?;
            }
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
