//! Deterministic textual MIR formatting and content fingerprinting.

use super::{
    AggregateKind, Body, BodyOwner, Edge, Inst, InstKind, LocalKind, MirCallTarget,
    MirConstantValue, MirTy, MirTypeEnv, ObligationOp, Phase, PlaceProjection, Region, Structure,
    Terminator, ValueProjection,
};
use crate::util::sha256_hex;
use std::fmt::Write;

/// Functions and tests are ordered by their stable arena indices.
pub fn format_module<E: MirTypeEnv, P: Phase>(
    module: &super::MirModule<E::Ty, P>,
    env: &E,
) -> String {
    module
        .functions
        .values()
        .chain(module.tests.values())
        .map(|b| format_body(&b.0, env))
        .collect()
}

pub use dump_body as format_body;

/// Deterministic human-readable dump of a MIR body, independent of checkout paths
/// and memory addresses.
pub fn dump_body<E: MirTypeEnv, P: Phase>(body: &Body<E::Ty, P>, env: &E) -> String {
    let mut out = String::new();
    match &body.owner {
        BodyOwner::Function { id, name } => {
            writeln!(
                out,
                "fn {name}#{} -> {} {{",
                id.0,
                env.format_ty(&body.return_ty)
            )
            .unwrap();
        }
        BodyOwner::Test { index, name } => {
            writeln!(
                out,
                "test \"{name}\"#{index} -> {} {{",
                env.format_ty(&body.return_ty)
            )
            .unwrap();
        }
    }

    if let Some(provider) = &body.semantics.provider {
        writeln!(
            out,
            "  ; accessor yields {} resume ps{}",
            env.format_ty(&provider.yielded_ty),
            provider.pending_spec.0
        )
        .unwrap();
    }
    match &body.structure {
        Structure::Structured(tree) => {
            writeln!(
                out,
                "  ; structure: structured ({} regions)",
                tree.markers.len()
            )
            .unwrap();
            for (header, region) in &tree.markers {
                match region {
                    Region::Selection { merge } => {
                        writeln!(out, "  ;   selection bb{} -> merge bb{}", header.0, merge.0)
                            .unwrap();
                    }
                    Region::Loop {
                        continuing,
                        merge,
                        bound,
                    } => {
                        writeln!(
                            out,
                            "  ;   loop bb{} (continuing bb{}, merge bb{}, bound {:?})",
                            header.0, continuing.0, merge.0, bound
                        )
                        .unwrap();
                        if let super::LoopBound::Comptime(id) = bound {
                            writeln!(out, "  ;     {:?}", body.semantics.comptime_loops[*id])
                                .unwrap();
                        }
                    }
                }
            }
        }
        Structure::General => {
            writeln!(out, "  ; structure: general").unwrap();
        }
    }

    if !body.locals.is_empty() {
        writeln!(out, "  locals:").unwrap();
        for (id, local) in body.locals.iter_enumerated() {
            let kind = match local.kind {
                LocalKind::Param { index, intent } => format!("param({index}, {intent:?})"),
                LocalKind::User => "user".into(),
                LocalKind::Temp => "temp".into(),
                LocalKind::SiteTag { activation } => format!("site_tag(open#{})", activation.0),
                LocalKind::ProjectionBinding { activation } => {
                    format!("projection(open#{})", activation.0)
                }
                LocalKind::ScopeRegistrar => "scope_registrar".into(),
                LocalKind::GpuRegistrar { scope_id } => format!("gpu_registrar({scope_id})"),
                LocalKind::CancelContext { .. } => "cancel_context".into(),
            };
            let mutability = if local.mutable { "mut " } else { "" };
            writeln!(
                out,
                "    l{}: {}{} ; {} ({})",
                id.0,
                mutability,
                env.format_ty(&local.ty),
                local.name,
                kind
            )
            .unwrap();
        }
    }

    if !body.semantics.pending_specs.is_empty() {
        writeln!(out, "  pending_specs:").unwrap();
        for (id, spec) in body.semantics.pending_specs.iter_enumerated() {
            let routes: Vec<String> = spec
                .routes
                .iter()
                .enumerate()
                .map(|(i, r)| match &r.payload_ty {
                    Some(ty) => format!("{i}:{:?}({})", r.route, format_mir_ty(ty, env)),
                    None => format!("{i}:{:?}", r.route),
                })
                .collect();
            let tag = if spec.needs_tag() {
                "tagged"
            } else {
                "singleton/untagged"
            };
            writeln!(out, "    ps{} [{tag}]: [{}]", id.0, routes.join(", ")).unwrap();
        }
    }

    for (bb, block) in body.blocks.iter_enumerated() {
        write!(out, "  bb{}", bb.0).unwrap();
        if !block.params.is_empty() {
            let params: Vec<String> = block
                .params
                .iter()
                .map(|v| format!("v{}: {}", v.0, format_mir_ty(&body.values[*v].ty, env)))
                .collect();
            write!(out, "({})", params.join(", ")).unwrap();
        }
        writeln!(out, ":").unwrap();
        for inst in &block.instructions {
            write_inst(&mut out, body, inst, env);
        }
        write_terminator(&mut out, body, &block.terminator);
    }

    writeln!(out, "}}").unwrap();
    out
}

/// Hash the complete ordered arenas, not the abbreviated human-readable dump.
/// Exclude source locations, allocation counters and the owner's program ordinal.
pub fn fingerprint<E: MirTypeEnv, P: Phase>(body: &Body<E::Ty, P>, env: &E) -> String {
    // Replace program ordinals with indices into a body-local semantic table.
    let mut body = body.clone();
    // Diagnostic identities and source spans are not executable inputs.
    body.semantics.ownership = None;
    let sites = &mut body.semantics.provenance;
    sites.unsafe_sites.fill(NO_SPAN);
    sites.scopes.fill(NO_SPAN);
    sites.defers.fill(NO_SPAN);
    sites.pattern_branches.fill(NO_SPAN);
    for site in sites
        .assignments
        .values_mut()
        .chain(sites.branches.values_mut())
        .chain(sites.opens.values_mut())
    {
        *site = NO_SPAN;
    }
    for (_, site) in sites.transfers.values_mut() {
        *site = NO_SPAN;
    }
    for site in sites.loops.values_mut() {
        site.span = NO_SPAN;
        site.body_span = NO_SPAN;
        site.source_span = NO_SPAN;
    }
    for p in body.semantics.comptime_branches.iter_mut() {
        if let super::MirComptimePredicate::Scalar(e) = &mut p.predicate {
            clear_scalar_spans(&mut e.0);
        }
    }
    for p in body.semantics.comptime_loops.iter_mut() {
        match p {
            super::ComptimeLoopPlan::Range {
                start, end, span, ..
            } => {
                *span = NO_SPAN;
                clear_scalar_spans(&mut start.0);
                clear_scalar_spans(&mut end.0);
            }
            super::ComptimeLoopPlan::Pack { span, .. } => *span = NO_SPAN,
        }
    }
    let mut targets = Vec::new();
    let mut trait_slots = Vec::new();
    let mut canonical = |id: &mut crate::checked::FnId| {
        let key = super::lower::function_key(env, *id);
        id.0 = targets.len();
        targets.push(key);
    };
    for plan in body.semantics.calls.iter_mut() {
        match &mut plan.target {
            MirCallTarget::TraitMethod {
                trait_id,
                method_index,
                ..
            } => {
                let p = env.program();
                let tr = &p.traits[trait_id.0];
                let owner = p
                    .modules
                    .iter()
                    .find(|m| m.files.contains(&tr.span.file))
                    .map(|m| (&m.package_id, &m.module_id));
                trait_id.0 = trait_slots.len();
                trait_slots.push((owner, &tr.name, &tr.methods[*method_index].name));
                *method_index = 0;
            }
            MirCallTarget::Function { id, .. }
            | MirCallTarget::Callable {
                direct: Some(id), ..
            }
            | MirCallTarget::Builtin(super::MirBuiltinOp::GpuSubmit { kernel: id, .. }) => {
                canonical(id)
            }
            _ => {}
        }
    }
    for open in body.semantics.opens.iter_mut() {
        canonical(&mut open.accessor);
    }
    for c in body.semantics.constants.iter_mut() {
        if let MirConstantValue::FunctionAddress { id, .. } = &mut c.value {
            canonical(id);
        }
    }
    for i in body.blocks.iter_mut().flat_map(|bb| &mut bb.instructions) {
        if let InstKind::Effect(ObligationOp::EndStep { span, .. }) = &mut i.kind {
            *span = NO_SPAN;
        }
        if let InstKind::Spawn { direct, .. } = &mut i.kind {
            canonical(direct);
        }
    }
    let text = format!(
        "mir-v3:{targets:?}:{trait_slots:?}:{:02x?}",
        (
            &body.stable_key,
            &body.return_ty,
            body.param_count,
            body.entry,
            body.locals.as_slice(),
            body.values.as_slice(),
            body.places.as_slice(),
            body.blocks.as_slice(),
            body.scopes.as_slice(),
            body.obligations.as_slice(),
            &body.semantics,
            &body.structure
        )
    );
    sha256_hex(text.as_bytes())
}

const NO_SPAN: crate::diag::Span = crate::diag::Span {
    file: crate::diag::FileId(0),
    start: 0,
    end: 0,
};

// The checked scalar subset retained by MIR (see lower::comptime).
fn clear_scalar_spans(e: &mut crate::checked::CheckedExpr) {
    use crate::checked::{CheckedCondition, CheckedExprKind as Expr};
    e.id = crate::checked::ExprId(0);
    e.span = NO_SPAN;
    match &mut e.kind {
        Expr::Place(p) => p.span = NO_SPAN,
        Expr::Unary(_, x) => clear_scalar_spans(x),
        Expr::Binary(_, a, b) => {
            clear_scalar_spans(a);
            clear_scalar_spans(b);
        }
        Expr::Block(b) => {
            b.span = NO_SPAN;
            if let Some(x) = &mut b.tail {
                clear_scalar_spans(x);
            }
        }
        Expr::If(c, y, n) => {
            if let CheckedCondition::Value(x) = c.as_mut() {
                clear_scalar_spans(x);
            }
            y.span = NO_SPAN;
            if let Some(x) = &mut y.tail {
                clear_scalar_spans(x);
            }
            if let Some(x) = n {
                clear_scalar_spans(x);
            }
        }
        Expr::Catch(v, arm) => {
            clear_scalar_spans(v);
            arm.pattern.span = NO_SPAN;
            clear_scalar_spans(&mut arm.body);
        }
        Expr::Call(_, args) => {
            for a in args {
                clear_scalar_spans(&mut a.value);
            }
        }
        _ => (),
    }
}

fn format_mir_ty<E: MirTypeEnv>(ty: &MirTy<E::Ty>, env: &E) -> String {
    match ty {
        MirTy::Value(t) => env.format_ty(t),
        MirTy::PlaceRef(t) => format!("&place<{}>", env.format_ty(t)),
        MirTy::PendingExit(spec) => format!("PendingExit(ps{})", spec.0),
        MirTy::SiteTag(open) => format!("SiteTag(open#{})", open.0),
        MirTy::GpuScopeSlot => "GpuScopeSlot".into(),
    }
}

fn format_edge(edge: &Edge) -> String {
    if edge.arguments.is_empty() {
        format!("bb{}", edge.target.0)
    } else {
        let args: Vec<_> = edge.arguments.iter().map(|v| format!("v{}", v.0)).collect();
        format!("bb{}({})", edge.target.0, args.join(", "))
    }
}

fn format_place<Ty, P: Phase>(body: &Body<Ty, P>, place_id: super::PlaceId) -> String {
    let place = &body.places[place_id];
    let mut s = format!("l{}", place.root.0);
    for proj in &place.projections {
        match proj {
            PlaceProjection::Field(i) => write!(s, ".{i}").unwrap(),
            PlaceProjection::VariantPayload {
                variant: v,
                field: i,
            } => write!(s, ".{v:?}#{i}").unwrap(),
            PlaceProjection::Index {
                index,
                proven_in_bounds,
            } => {
                let tag = if *proven_in_bounds { "!" } else { "" };
                write!(s, "[v{}{tag}]", index.0).unwrap();
            }
            PlaceProjection::DerefBox => s.push_str(".*box"),
            PlaceProjection::DerefPlaceRef => s.push_str(".*"),
            PlaceProjection::Region(r) => write!(s, ".region({}, {})", r.0.0, r.1).unwrap(),
            PlaceProjection::Column(c, _) => write!(s, ".col({c})").unwrap(),
        }
    }
    s
}

fn write_inst<E: MirTypeEnv, P: Phase>(
    out: &mut String,
    body: &Body<E::Ty, P>,
    inst: &Inst,
    env: &E,
) {
    write!(out, "    ").unwrap();
    if let Some(res) = inst.result {
        write!(
            out,
            "v{}: {} = ",
            res.0,
            format_mir_ty(&body.values[res].ty, env)
        )
        .unwrap();
    }
    match &inst.kind {
        InstKind::Constant(id) => {
            let c = &body.semantics.constants[*id];
            match &c.value {
                MirConstantValue::FunctionAddress { id, type_args } if !type_args.is_empty() => {
                    writeln!(out, "const fn#{}{:?}", id.0, type_args).unwrap()
                }
                MirConstantValue::FunctionAddress { id, .. } => {
                    writeln!(out, "const fn#{}", id.0).unwrap()
                }
                MirConstantValue::Unit => writeln!(out, "const ()").unwrap(),
                MirConstantValue::Bool(b) => writeln!(out, "const {b}").unwrap(),
                MirConstantValue::Int(n) => writeln!(out, "const {n}").unwrap(),
                MirConstantValue::FloatBits { bits, is_f32 } => {
                    writeln!(out, "const f{} 0x{bits:x}", if *is_f32 { 32 } else { 64 }).unwrap()
                }
                MirConstantValue::ConstParam(i) => writeln!(out, "const param#{i}").unwrap(),
                MirConstantValue::ConstExpr(e) => writeln!(out, "const expr {e:?}").unwrap(),
                MirConstantValue::Str(s) => writeln!(out, "const {s:?}").unwrap(),
                MirConstantValue::Bytes(b) => writeln!(out, "const bytes({b:02x?})").unwrap(),
                MirConstantValue::NullPtr => writeln!(out, "const null").unwrap(),
            }
        }
        InstKind::Unary(op, v) => writeln!(out, "unary {op:?} v{}", v.0).unwrap(),
        InstKind::Binary(op, l, r) => writeln!(out, "binary {op:?} v{}, v{}", l.0, r.0).unwrap(),
        InstKind::Aggregate(kind, elems) => {
            let args: Vec<_> = elems.iter().map(|v| format!("v{}", v.0)).collect();
            let k = match kind {
                AggregateKind::Tuple => "tuple".into(),
                AggregateKind::Array => "array".into(),
                AggregateKind::Repeat(super::RepeatLen::Concrete(n)) => format!("repeat({n})"),
                AggregateKind::Repeat(super::RepeatLen::Symbolic(t)) => format!("repeat({t:?})"),
                AggregateKind::Record(id) => format!("record#{}", id.0),
                AggregateKind::Variant(v) => format!("variant({v:?})"),
                AggregateKind::Range { inclusive, open } => {
                    format!("range(inclusive={inclusive}, open={open})")
                }
            };
            writeln!(out, "aggregate {k} [{}]", args.join(", ")).unwrap();
        }
        InstKind::Project { base, projection } => {
            let p = match projection {
                ValueProjection::Field(i) => format!("field({i})"),
                ValueProjection::TupleIndex(i) => format!("tuple({i})"),
                ValueProjection::RangeStart => "range.start".into(),
                ValueProjection::RangeEnd => "range.end".into(),
                ValueProjection::RangeInclusive => "range.inclusive".into(),
                ValueProjection::RangeOpen => "range.open".into(),
            };
            writeln!(out, "project v{}.{p}", base.0).unwrap();
        }
        InstKind::Acquire(id) => {
            let plan = &body.semantics.accesses[*id];
            writeln!(
                out,
                "acquire({:?}) {}",
                plan.acquisition,
                format_place(body, plan.place)
            )
            .unwrap();
        }
        InstKind::PresentAddress {
            address,
            activation,
        } => match activation {
            Some(id) => writeln!(out, "present_address v{} open#{}", address.0, id.0).unwrap(),
            None => writeln!(out, "present_address v{}", address.0).unwrap(),
        },
        InstKind::AddressOf(place) => {
            writeln!(out, "addr_of {}", format_place(body, *place)).unwrap();
        }
        InstKind::Store(id) => {
            let plan = &body.semantics.stores[*id];
            if body.semantics.tentative_stores.contains(id) {
                out.push_str("tentative ");
            }
            let op = plan
                .op
                .map(|o| format!(" {o:?}="))
                .unwrap_or_else(|| " =".into());
            writeln!(
                out,
                "store {}{op} v{}",
                match plan.target {
                    super::StoreTarget::Place(p) => format_place(body, p),
                    super::StoreTarget::Address(v) => format!("*v{}", v.0),
                },
                plan.value.0
            )
            .unwrap();
        }
        InstKind::LoadIndex {
            base,
            index,
            proven_in_bounds,
        } => {
            let mode = if *proven_in_bounds {
                "proven"
            } else {
                "checked"
            };
            writeln!(
                out,
                "load_index({mode}) {}[v{}]",
                format_place(body, *base),
                index.0
            )
            .unwrap();
        }
        InstKind::StoreIndex {
            base,
            index,
            value,
            proven_in_bounds,
        } => {
            let mode = if *proven_in_bounds {
                "proven"
            } else {
                "checked"
            };
            writeln!(
                out,
                "store_index({mode}) v{}[v{}] = v{}",
                base.0, index.0, value.0
            )
            .unwrap();
        }
        InstKind::MakeSpan { place, mutable } => {
            let kind = if *mutable { "mut_span" } else { "span" };
            writeln!(out, "{kind} {}", format_place(body, *place)).unwrap();
        }
        InstKind::MakeEnvironment(id) => {
            let plan = &body.semantics.environments[*id];
            let caps: Vec<_> = plan
                .captures
                .iter()
                .map(|c| format!("v{}:{:?}", c.value.0, c.intent))
                .collect();
            writeln!(out, "make_env [{}]", caps.join(", ")).unwrap();
        }
        InstKind::Call(id) => {
            let plan = &body.semantics.calls[*id];
            let target = match &plan.target {
                MirCallTarget::Function { id, type_args } if !type_args.is_empty() => {
                    let args = type_args
                        .iter()
                        .map(|t| env.format_ty(t))
                        .collect::<Vec<_>>();
                    format!("fn#{}[{}]", id.0, args.join(", "))
                }
                MirCallTarget::Function { id, .. } => format!("fn#{}", id.0),
                MirCallTarget::TraitMethod {
                    trait_id,
                    method_index,
                    ..
                } => format!("trait#{}::m{method_index}", trait_id.0),
                MirCallTarget::Callable { callee, direct } => {
                    format!("callable(v{}, direct={direct:?})", callee.0)
                }
                MirCallTarget::Erase(kind) => format!("erase({kind:?})"),
                MirCallTarget::DynMethod { slot, .. } => format!("dyn#{slot}"),
                MirCallTarget::Builtin(op) => format!("builtin({op:?})"),
            };
            let args: Vec<_> = plan
                .args
                .iter()
                .map(|a| {
                    format!(
                        "p{}:{}v{}",
                        a.parameter,
                        if a.is_pack_spread { "..." } else { "" },
                        a.value.0
                    )
                })
                .collect();
            writeln!(out, "call {target}({})", args.join(", ")).unwrap();
        }
        InstKind::Spawn {
            registrar,
            task_env,
            direct,
        } => {
            writeln!(
                out,
                "spawn(scope=v{}, env=v{}, fn#{})",
                registrar.0, task_env.0, direct.0
            )
            .unwrap();
        }
        InstKind::JoinTask(v) => writeln!(out, "join_task v{}", v.0).unwrap(),
        InstKind::BeginExit {
            spec,
            route_index,
            payload,
            ..
        } => match payload {
            Some(v) => writeln!(out, "begin_exit ps{}#{route_index}(v{})", spec.0, v.0).unwrap(),
            None => writeln!(out, "begin_exit ps{}#{route_index}()", spec.0).unwrap(),
        },
        InstKind::PrepareCrossing { pending, scope } => {
            writeln!(out, "prepare_crossing v{} over l{}", pending.0, scope.0).unwrap();
        }
        InstKind::ForwardPending {
            pending,
            from_spec,
            to_spec,
            ..
        } => {
            writeln!(
                out,
                "forward_pending v{} (ps{} -> ps{})",
                pending.0, from_spec.0, to_spec.0
            )
            .unwrap();
        }
        InstKind::ExtractPendingPayload {
            pending,
            spec,
            route_index,
        } => {
            writeln!(
                out,
                "extract_pending v{} ps{}#{route_index}",
                pending.0, spec.0
            )
            .unwrap();
        }
        InstKind::IsVariant { value, variant } => {
            writeln!(out, "is_variant v{} == {variant:?}", value.0).unwrap();
        }
        InstKind::VariantField {
            value,
            variant,
            field,
        } => {
            writeln!(out, "variant_field v{}.{variant:?}#{field}", value.0).unwrap();
        }
        InstKind::Effect(op) => match op {
            ObligationOp::EnterScope {
                registrar,
                deadline,
            } => writeln!(
                out,
                "effect enter_scope l{} (deadline={deadline:?})",
                registrar.0
            )
            .unwrap(),
            ObligationOp::EnterCancelContext { slot, deadline } => writeln!(
                out,
                "effect enter_cancel l{} (deadline=v{})",
                slot.0, deadline.0
            )
            .unwrap(),
            ObligationOp::ExitCancelContext { slot } => {
                writeln!(out, "effect exit_cancel l{}", slot.0).unwrap()
            }
            ObligationOp::CancelScope { registrar } => {
                writeln!(out, "effect cancel_scope l{}", registrar.0).unwrap()
            }
            ObligationOp::DrainScope { registrar } => {
                writeln!(out, "effect drain_scope l{}", registrar.0).unwrap()
            }
            ObligationOp::InitGpuScope { slot } => {
                writeln!(out, "effect init_gpu_scope l{}", slot.0).unwrap()
            }
            ObligationOp::DrainGpu { slot, pending } => match pending {
                Some(v) => {
                    writeln!(out, "effect drain_gpu l{} (pending=v{})", slot.0, v.0).unwrap()
                }
                None => writeln!(out, "effect drain_gpu l{} (normal)", slot.0).unwrap(),
            },
            ObligationOp::DropLocal { local } => {
                writeln!(out, "effect drop_local l{}", local.0).unwrap()
            }
            ObligationOp::DropValue { value } => {
                writeln!(out, "effect drop_value v{}", value.0).unwrap()
            }
            ObligationOp::IterationInvariant { entry } => {
                writeln!(out, "effect iteration_invariant bb{}", entry.0).unwrap()
            }
            ObligationOp::EndStep { receiver, .. } => {
                writeln!(out, "effect end_step %{}", receiver.0).unwrap()
            }
            ObligationOp::BindProjection {
                activation,
                binding,
                receiver,
                collection,
            } => writeln!(
                out,
                "effect bind_projection open{} l{} %{} {collection:?}",
                activation.0, binding.0, receiver.0
            )
            .unwrap(),
            ObligationOp::BindAlias {
                local,
                source,
                from,
            } => writeln!(out, "effect bind_alias l{} %{} {from:?}", local.0, source.0).unwrap(),
            ObligationOp::LiveUses(values) => writeln!(out, "effect live_uses {values:?}").unwrap(),
            ObligationOp::StorageDead { local } => {
                writeln!(out, "effect storage_dead l{}", local.0).unwrap()
            }
            ObligationOp::EndProjection {
                activation,
                binding,
            } => writeln!(
                out,
                "effect end_projection open#{} l{}",
                activation.0, binding.0
            )
            .unwrap(),
            ObligationOp::ProtectPlace { place, site } => writeln!(
                out,
                "effect protect_place {} site#{}",
                format_place(body, *place),
                site.0
            )
            .unwrap(),
            ObligationOp::ReportError { value } => {
                writeln!(out, "effect report_error v{}", value.0).unwrap()
            }
        },
        InstKind::Device(dev) => writeln!(out, "device {dev:?}").unwrap(),
    }
}

fn write_terminator<Ty, P: Phase>(out: &mut String, body: &Body<Ty, P>, term: &Terminator) {
    write!(out, "    ").unwrap();
    match term {
        Terminator::Goto(e) => writeln!(out, "goto {}", format_edge(e)).unwrap(),
        Terminator::ComptimeBranch(id) => {
            let p = &body.semantics.comptime_branches[*id];
            writeln!(
                out,
                "comptime {:?} ? {} : {}",
                p.predicate,
                format_edge(&p.yes),
                format_edge(&p.no)
            )
            .unwrap();
        }
        Terminator::Branch { condition, yes, no } => {
            writeln!(
                out,
                "branch v{} ? {} : {}",
                condition.0,
                format_edge(yes),
                format_edge(no)
            )
            .unwrap();
        }
        Terminator::SwitchVariant {
            value,
            arms,
            default,
        } => {
            let parts: Vec<_> = arms
                .iter()
                .map(|a| format!("{:?} => {}", a.variant, format_edge(&a.edge)))
                .collect();
            match default {
                Some(d) => writeln!(
                    out,
                    "switch_variant v{} [{}] else {}",
                    value.0,
                    parts.join(", "),
                    format_edge(d)
                )
                .unwrap(),
                None => {
                    writeln!(out, "switch_variant v{} [{}]", value.0, parts.join(", ")).unwrap()
                }
            }
        }
        Terminator::Checked {
            operation,
            success,
            trap,
        } => {
            let op = &body.semantics.checked_ops[*operation];
            writeln!(
                out,
                "checked {:?} -> ok {}, trap {}",
                op.kind,
                format_edge(success),
                format_edge(trap)
            )
            .unwrap();
        }
        Terminator::OpenAccessor(id) => {
            let open = &body.semantics.opens[*id];
            let entry = match &open.target {
                crate::mir::OpenTarget::Call {
                    receiver,
                    args,
                    hit,
                    finish,
                } => {
                    write!(
                        out,
                        "open_accessor open#{} (fn#{}, ps{}, receiver=v{}",
                        id.0, open.accessor.0, open.pending_spec.0, receiver.0
                    )
                    .unwrap();
                    for (i, v) in args {
                        write!(out, ", arg{i}=v{}", v.0).unwrap();
                    }
                    write!(out, ") -> hit {}", format_edge(hit)).unwrap();
                    if !open.always || open.fallible {
                        write!(out, ", miss {}", format_edge(finish)).unwrap();
                    }
                    writeln!(out).unwrap();
                    return;
                }
                crate::mir::OpenTarget::Inlined(entry) => entry,
            };
            let mode = match open.yield_site_count {
                0 => "no-yield",
                1 => "single-yield",
                _ => "multi-yield",
            };
            writeln!(
                out,
                "open_accessor open#{} (fn#{}, {mode}, ps{}) -> {}",
                id.0,
                open.accessor.0,
                open.pending_spec.0,
                format_edge(entry)
            )
            .unwrap();
        }
        Terminator::Yield { address, resume } => writeln!(
            out,
            "yield v{} -> resume {}",
            address.0,
            format_edge(resume)
        )
        .unwrap(),
        Terminator::Complete { pending, result } => {
            write!(out, "complete pending=v{}", pending.0).unwrap();
            if let Some(v) = result {
                write!(out, " result=v{}", v.0).unwrap();
            }
            writeln!(out).unwrap();
        }
        Terminator::AccessorYield(id) => {
            let y = &body.semantics.yields[*id];
            writeln!(
                out,
                "accessor_yield open#{} site#{} addr=v{} -> {}",
                y.activation.0,
                y.site_index,
                y.address.0,
                format_edge(&y.caller_body)
            )
            .unwrap();
        }
        Terminator::Resume(id) => {
            let r = &body.semantics.resumes[*id];
            if !P::IS_SPECIALIZED
                && let [target] = &*r.targets
            {
                writeln!(
                    out,
                    "resume open#{} -> finish {}",
                    r.activation.0,
                    format_edge(&target.edge)
                )
                .unwrap();
                return;
            }
            let targets: Vec<_> = r
                .targets
                .iter()
                .map(|t| format!("site#{} => {}", t.site_index, format_edge(&t.edge)))
                .collect();
            let mode = if r.is_direct() { "direct" } else { "tagged" };
            writeln!(
                out,
                "resume({mode}) open#{} [{}]",
                r.activation.0,
                targets.join(", ")
            )
            .unwrap();
        }
        Terminator::DispatchPending(id) => {
            let d = &body.semantics.dispatches[*id];
            let arms: Vec<_> = d
                .arms
                .iter()
                .map(|a| format!("r{} => {}", a.route_index, format_edge(&a.edge)))
                .collect();
            let mode = if d.is_direct() { "direct" } else { "tagged" };
            writeln!(
                out,
                "dispatch_pending({mode}) ps{} [{}]",
                d.spec.0,
                arms.join(", ")
            )
            .unwrap();
        }
        Terminator::Return(Some(v)) => writeln!(out, "return v{}", v.0).unwrap(),
        Terminator::Return(None) => writeln!(out, "return").unwrap(),
        Terminator::Trap(id) => {
            let t = &body.semantics.traps[*id];
            writeln!(out, "trap {:?}", t.message).unwrap();
        }
        Terminator::Unreachable => writeln!(out, "unreachable").unwrap(),
    }
}
