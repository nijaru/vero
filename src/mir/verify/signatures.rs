use super::*;
use crate::checked::{BinaryOp as B, Operator, TraitRef, Type, UnaryOp, VariantId, VariantPayload};
use crate::mir::{Inst, MirConstantValue as C, StoreTarget};

fn integer(t: &Type) -> bool {
    matches!(
        t,
        Type::Int
            | Type::UInt
            | Type::I8
            | Type::I16
            | Type::I32
            | Type::I64
            | Type::U8
            | Type::U16
            | Type::U32
            | Type::U64
            | Type::Index(_)
    )
}
fn element(t: &Type) -> Option<&Type> {
    match t {
        Type::Mask(_) => Some(&Type::Bool),
        Type::Simd(elem, _)
        | Type::Array { elem, .. }
        | Type::Span(elem)
        | Type::MutSpan(elem)
        | Type::List(elem)
        | Type::Deque(elem) => Some(elem),
        _ => None,
    }
}

impl<E: MirTypeEnv, P: Phase> BodyVerifier<'_, E, P> {
    fn vector_operator(&self, vector: &Type, op: Operator, bb: BlockId, dom: &Dominators) -> bool {
        let Type::Simd(lane, _) = vector else {
            return false;
        };
        let program = self.env.program();
        let Some(trait_id) = program.builtins.operator_trait(op) else {
            return false;
        };
        let empty = crate::checked::GenericParams::default();
        let generics = match self.body.owner {
            crate::mir::BodyOwner::Function { id, .. } if self.env.is_generic() => {
                program.functions.get(id.0).map_or(&empty, |f| &f.generics)
            }
            _ => &empty,
        };
        let bound = TraitRef {
            trait_id,
            args: vec![],
        };
        let supports = |env| {
            lane.is_simd_lane_in(program, env) && vector.implements_trait(program, env, &bound)
        };
        if supports(generics) {
            return true;
        }
        if !self.symbolic(lane) {
            return false;
        }
        // Capability evidence is scoped to the true edge. The checker may
        // have learned both SimdLane and the operator in enclosing arms.
        let mut local = generics.clone();
        for plan in self.body.semantics.comptime_branches.iter() {
            if let crate::mir::MirComptimePredicate::Capability(ty, witness) = &plan.predicate
                && plan.yes.target != plan.no.target
                && dom.dominates(plan.yes.target, bb)
                && dom.predecessors(plan.yes.target).len() == 1
                && !matches!(ty, Type::Param(i) if *i >= local.params.len())
            {
                local.assume_trait(ty, witness);
            }
        }
        supports(&local)
    }

    fn symbolic(&self, t: &Type) -> bool {
        self.env.is_generic() && super::intrinsics::symbolic(t)
    }
    fn indexed_element(&self, t: &Type, item: &Type) -> bool {
        use crate::checked::gpu::GpuType;
        match self.env.program().gpu.descriptor(t) {
            Some((GpuType::Tile, [elem, _, width])) => {
                matches!(self.env.program().gpu.descriptor(item),Some((GpuType::TileRow,[e,w])) if e==elem && w==width)
            }
            Some((
                GpuType::Span | GpuType::MutSpan | GpuType::TileRow | GpuType::Partition,
                [elem, ..],
            )) => elem == item,
            _ => element(t) == Some(item) || self.symbolic(t),
        }
    }
    fn variant(
        &self,
        t: &Type,
        id: VariantId,
        field: Option<usize>,
        result: Option<&Type>,
    ) -> bool {
        if self.symbolic(t) {
            return true;
        }
        let payload = match (t, id) {
            (Type::Option(_), VariantId::None) => return field.is_none(),
            (Type::Option(t), VariantId::Some)
            | (Type::Result { ok: t, .. }, VariantId::Ok)
            | (Type::Result { err: t, .. }, VariantId::Err) => t.as_ref(),
            (Type::Enum(e, args), VariantId::Enum(owner, i)) if *e == owner => {
                let Some(v) = self
                    .env
                    .program()
                    .enums
                    .get(e.0)
                    .and_then(|e| e.variants.get(i))
                else {
                    return false;
                };
                let Some(i) = field else { return true };
                let ty = match &v.payload {
                    VariantPayload::Unit => None,
                    VariantPayload::Tuple(ts) => ts.get(i),
                    VariantPayload::Record(fs) => fs.get(i).map(|f| &f.ty),
                };
                return ty.is_some_and(|t| Some(&t.substitute(args)) == result);
            }
            _ => return false,
        };
        field.is_none() || (field == Some(0) && Some(payload) == result)
    }
    pub(super) fn valid_argument(
        &self,
        value: ValueId,
        intent: crate::checked::ParamIntent,
        expected: &Type,
        exact: bool,
    ) -> bool {
        let indirect = if self.env.is_generic() {
            crate::mir::lower::maybe_indirect_input(intent, expected)
        } else {
            crate::mir::lower::indirect_input(intent, expected)
        };
        let symbolic = |t: &Type| !exact && self.symbolic(t);
        let actual = match &self.body.values[value].ty {
            MirTy::PlaceRef(t) if indirect || matches!(expected, Type::Dyn(_)) => {
                self.env.checked_type(t)
            }
            MirTy::Value(t)
                if !indirect
                    || matches!(expected, Type::MutSpan(_))
                    || (!P::IS_SPECIALIZED
                        && matches!(expected, Type::Callable(_))
                        && matches!(self.env.checked_type(t), Type::FnPointer(_)))
                    || symbolic(expected) =>
            {
                self.env.checked_type(t)
            }
            _ => return false,
        };
        // Passing mode is selected before resolving associated types (e.g. Key.Query).
        let normalized;
        let expected = if exact && actual != expected {
            let program = self.env.program();
            let empty = crate::checked::GenericParams::default();
            let generics = match self.body.owner {
                crate::mir::BodyOwner::Function { id, .. } => {
                    program.functions.get(id.0).map_or(&empty, |f| &f.generics)
                }
                _ => &empty,
            };
            normalized = expected.normalize(program, generics);
            &normalized
        } else {
            expected
        };
        if actual == expected || symbolic(actual) || symbolic(expected) {
            return true;
        }
        match (actual, expected) {
            (Type::MutSpan(a), Type::Span(b)) => a == b,
            (source, Type::Callable(sig)) if !P::IS_SPECIALIZED => {
                let actual = match source {
                    Type::Closure(shape) => &*shape.argument_signature(self.env.program()),
                    Type::Callable(sig) => sig.as_ref(),
                    Type::FnPointer(ptr) => &crate::checked::CallableSignature {
                        owned: true,
                        ..(**ptr).clone()
                    },
                    _ => return false,
                };
                sig.accepts_with(actual, |a, b| a == b || symbolic(a) || symbolic(b))
            }
            _ => {
                intent.access() != crate::checked::ParamIntent::Mut
                    && expected.widens_pointer(actual)
            }
        }
    }
    pub(super) fn valid_signature(&self, i: &Inst, bb: BlockId, dom: &Dominators) -> bool {
        let b = self.body;
        let s = &b.semantics;
        let ty = |v: ValueId| &b.values[v].ty;
        let val = |v: ValueId| ty(v).as_value().map(|t| self.env.checked_type(t));
        let place = |p| self.env.checked_type(&b.places[p].ty);
        let result = i.result.map(ty);
        let out = i.result.and_then(val);
        let boolean = Some(&Type::Bool);
        let deadline_ty = |v| matches!(val(v),Some(Type::Struct(id,args)) if args.is_empty() && self.env.program().structs.get(id.0).is_some_and(|s|s.name=="Instant"));
        if matches!(result, Some(MirTy::PendingExit(_)))
            && !matches!(
                i.kind,
                InstKind::BeginExit { .. }
                    | InstKind::ForwardPending { .. }
                    | InstKind::PrepareCrossing { .. }
                    | InstKind::ExtractPendingPayload { .. }
            )
        {
            return false;
        }
        match &i.kind {
            InstKind::Constant(id) => {
                let c = &s.constants[*id];
                let t = self.env.checked_type(&c.ty);
                if let Some(MirTy::SiteTag(open)) = result {
                    return matches!(c.value,C::Int(n) if n>=0 && n<i128::from(s.opens[*open].yield_site_count))
                        && *t == Type::Int;
                }
                out == Some(t)
                    && match &c.value {
                        C::Bool(_) => *t == Type::Bool,
                        C::Int(_) => integer(t) || self.symbolic(t),
                        C::Unit => *t == Type::Void,
                        C::FloatBits { is_f32, bits } => {
                            if *is_f32 {
                                *t == Type::F32 && *bits <= u64::from(u32::MAX)
                            } else {
                                *t == Type::F64
                            }
                        }
                        C::NullPtr => matches!(t, Type::RawPtr(..) | Type::CaptureAddress),
                        C::FunctionAddress { .. } => {
                            matches!(t, Type::FnPointer(_) | Type::Callable(_))
                        }
                        C::Str(_) => *t == Type::Str,
                        C::Bytes(_) => element(t) == Some(&Type::U8),
                        C::ConstParam(_) | C::ConstExpr(_) => !P::IS_SPECIALIZED,
                    }
            }
            InstKind::Unary(op, v) => {
                out == val(*v)
                    && out.is_some_and(|t| {
                        if matches!(t, Type::Simd(..)) {
                            return self.vector_operator(t, Operator::Unary(*op), bb, dom);
                        }
                        self.symbolic(t)
                            || match op {
                                UnaryOp::Not => matches!(t, Type::Bool | Type::Mask(_)),
                                UnaryOp::BitNot => {
                                    integer(t) || matches!(t, Type::Mask(_) | Type::Bool)
                                }
                                UnaryOp::Negate => {
                                    integer(t)
                                        || matches!(t, Type::F32 | Type::F64 | Type::Param(_))
                                }
                            }
                    })
            }
            InstKind::Binary(op, l, r) => {
                let (Some(a), Some(z)) = (val(*l), val(*r)) else {
                    return false;
                };
                let numeric = |t: &Type| integer(t) || self.symbolic(t);
                match op {
                    B::And | B::Or => a == z && *a == Type::Bool && out == boolean,
                    B::Eq | B::Ne | B::Lt | B::Le | B::Gt | B::Ge => a == z && out == boolean,
                    _ if matches!(a, Type::Simd(..)) => {
                        a == z
                            && out == Some(a)
                            && self.vector_operator(a, Operator::Binary(*op), bb, dom)
                    }
                    B::Shl | B::Shr => numeric(a) && numeric(z) && out == Some(a),
                    B::BitAnd | B::BitOr | B::BitXor => {
                        a == z
                            && (numeric(a) || matches!(a, Type::Mask(_) | Type::Bool))
                            && out == Some(a)
                    }
                    _ => {
                        a == z
                            && out == Some(a)
                            && (numeric(a) || matches!(a, Type::F32 | Type::F64 | Type::Param(_)))
                    }
                }
            }
            InstKind::Acquire(id) => {
                let p = s.accesses[*id].place;
                match b.locals[b.places[p].root].kind {
                    LocalKind::SiteTag { activation } => {
                        result == Some(&MirTy::SiteTag(activation))
                    }
                    _ => out == Some(place(p)),
                }
            }
            InstKind::PresentAddress {
                address,
                activation,
            } => {
                let yielded = match activation {
                    Some(id) => &b.locals[s.opens[*id].binding].ty,
                    None => &s.provider.as_ref().unwrap().yielded_ty,
                };
                val(*address) == Some(&Type::CaptureAddress)
                    && matches!(result,Some(MirTy::PlaceRef(t)) if t==yielded)
            }
            InstKind::AddressOf(p) => {
                matches!(result,Some(MirTy::PlaceRef(t)) if t==&b.places[*p].ty)
            }
            InstKind::Store(id) => {
                let plan = &s.stores[*id];
                if result.is_some() {
                    return false;
                }
                match plan.target {
                    StoreTarget::Place(p) => {
                        let dst = &b.places[p];
                        if let LocalKind::SiteTag { activation } = b.locals[dst.root].kind {
                            return plan.op.is_none()
                                && ty(plan.value) == &MirTy::SiteTag(activation);
                        }
                        plan.op.is_none()
                            && (self.accepts_value(&dst.ty, ty(plan.value))
                                || (dst.projections.is_empty()
                                    && (b.locals[dst.root].borrowed
                                        || matches!(
                                            b.locals[dst.root].kind,
                                            LocalKind::ProjectionBinding { .. }
                                        ))
                                    && matches!(ty(plan.value),MirTy::PlaceRef(t) if t==&dst.ty)))
                    }
                    StoreTarget::Address(v) => {
                        matches!(ty(v),MirTy::PlaceRef(t) if self.accepts_value(t, ty(plan.value)))
                    }
                }
            }
            InstKind::LoadIndex { base, index, .. } => {
                val(*index).is_some_and(|t| integer(t) || self.symbolic(t))
                    && out.is_some_and(|item| self.indexed_element(place(*base), item))
            }
            InstKind::StoreIndex {
                base, index, value, ..
            } => {
                result.is_none()
                    && val(*index).is_some_and(|t| integer(t) || self.symbolic(t))
                    && val(*value).is_some()
                    && match ty(*base) {
                        MirTy::PlaceRef(t) => match self.env.checked_type(t) {
                            Type::Simd(elem, n) => {
                                val(*value) == Some(elem.as_ref())
                                    && matches!(val(*index),Some(Type::Index(bound)) if bound==n)
                            }
                            ty => val(*value).is_some_and(|item| self.indexed_element(ty, item)),
                        },
                        _ => false,
                    }
            }
            InstKind::MakeSpan { place: p, mutable } => {
                matches!(
                    (mutable, out),
                    (true, Some(Type::MutSpan(_))) | (false, Some(Type::Span(_)))
                ) && (out.and_then(element) == element(place(*p)) || self.symbolic(place(*p)))
            }
            InstKind::IsVariant { value, variant } => {
                out == boolean && val(*value).is_some_and(|t| self.variant(t, *variant, None, None))
            }
            InstKind::VariantField {
                value,
                variant,
                field,
            } => {
                out.is_some()
                    && val(*value).is_some_and(|t| self.variant(t, *variant, Some(*field), out))
            }
            InstKind::Spawn {
                registrar,
                task_env,
                ..
            } => {
                val(*registrar) == Some(&Type::Scope)
                    && matches!(
                        val(*task_env),
                        Some(
                            Type::Tuple(_)
                                | Type::Closure(_)
                                | Type::Callable(_)
                                | Type::FnPointer(_)
                        )
                    )
                    && matches!(out, Some(Type::Result { ok, err }) if matches!(&**ok, Type::TaskHandle(_)) && match &**err {
                        Type::Enum(..) => true,
                        // An explicit spawn input is the first capture; refusal returns it.
                        Type::Tuple(pair) => {
                            let first = match val(*task_env) {
                                Some(Type::Tuple(fields)) => fields.first(),
                                Some(Type::Closure(shape)) => shape.fields.first().map(|(_, ty)| ty),
                                _ => None,
                            };
                            matches!(pair.as_slice(), [Type::Enum(..), item] if Some(item) == first)
                        }
                        _ => false,
                    })
            }
            InstKind::JoinTask(v) => {
                matches!(val(*v),Some(Type::TaskHandle(t)) if out==Some(t.as_ref()))
            }
            InstKind::Effect(op) => {
                result.is_none()
                    && match *op {
                        ObligationOp::EnterScope { deadline, .. } => {
                            deadline.is_none_or(deadline_ty)
                        }
                        ObligationOp::EnterCancelContext { slot, deadline } => {
                            matches!(b.locals[slot].kind, LocalKind::CancelContext { .. })
                                && deadline_ty(deadline)
                        }
                        ObligationOp::ExitCancelContext { slot } => {
                            matches!(b.locals[slot].kind, LocalKind::CancelContext { .. })
                        }
                        ObligationOp::DropValue { value } | ObligationOp::ReportError { value } => {
                            val(value).is_some()
                        }
                        ObligationOp::EndProjection {
                            activation,
                            binding,
                        } => s.opens[activation].binding == binding,
                        _ => true,
                    }
            }
            InstKind::Call(id) => {
                let plan = &s.calls[*id];
                let t = &plan.return_ty;
                use crate::mir::MirCallTarget;
                let valid_args = |params: &[(crate::checked::ParamIntent, Type)], ret: &Type| {
                    let expected = self.env.checked_type(t);
                    let pack = match &plan.target {
                        MirCallTarget::Function { id, .. } if self.env.is_generic() => self
                            .env
                            .program()
                            .pack(&self.env.program().functions[id.0].params)
                            .map(|(i, _)| i),
                        _ => None,
                    };
                    if (pack.is_none() && params.len() != plan.args.len())
                        || !(ret == expected || self.symbolic(ret) || self.symbolic(expected))
                    {
                        return false;
                    }
                    let mut seen = BTreeSet::new();
                    let valid = plan.args.iter().all(|a| {
                        if pack == Some(a.parameter) {
                            // A pack may receive zero or more operands, each with its own witness.
                            return matches!(ty(a.value), MirTy::Value(_) | MirTy::PlaceRef(_));
                        }
                        let Some((intent, expected)) = params.get(a.parameter) else {
                            return false;
                        };
                        if a.is_pack_spread || !seen.insert(a.parameter) {
                            return false;
                        }
                        self.valid_argument(a.value, *intent, expected, false)
                    });
                    valid && seen.len() + usize::from(pack.is_some()) == params.len()
                };
                // A copy of the bits is not a reference to the atomic storage.
                // Likewise a launch must name an actual checked kernel, not just
                // a function with a compatible host signature.
                if let MirCallTarget::Builtin(op) = &plan.target {
                    use crate::checked::{BuiltinOp, SyncKind, SyncOp};
                    use crate::mir::MirBuiltinOp;
                    match op {
                        MirBuiltinOp::Checked(BuiltinOp::Sync(SyncOp::Atomic(_))) => {
                            let Some(receiver) = plan.args.first() else {
                                return false;
                            };
                            if receiver.parameter != 0
                                || !matches!(ty(receiver.value), MirTy::PlaceRef(t) if matches!(self.env.checked_type(t),Type::Sync(SyncKind::Atomic,_)))
                            {
                                return false;
                            }
                        }
                        MirBuiltinOp::GpuSubmit { kernel, .. } => {
                            let program = self.env.program();
                            if !program.gpu.kernels.contains_key(kernel)
                                || !program
                                    .functions
                                    .get(kernel.0)
                                    .is_some_and(|f| f.params.len() + 1 == plan.args.len())
                            {
                                return false;
                            }
                        }
                        MirBuiltinOp::GpuDownload { .. } if plan.args.len() != 3 => return false,
                        _ => {}
                    }
                }
                if let MirCallTarget::Builtin(
                    op @ (crate::mir::MirBuiltinOp::MapEntryFactory { .. }
                    | crate::mir::MirBuiltinOp::Checked(
                        crate::checked::BuiltinOp::Raw(_)
                        | crate::checked::BuiltinOp::Simd(_)
                        | crate::checked::BuiltinOp::SimdChunks { .. }
                        | crate::checked::BuiltinOp::SimdChunksVisit { .. },
                    )),
                ) = &plan.target
                {
                    let mut args = vec![None; plan.args.len()];
                    for arg in &plan.args {
                        let Some(slot) = args.get_mut(arg.parameter) else {
                            return false;
                        };
                        let (MirTy::Value(t) | MirTy::PlaceRef(t)) = ty(arg.value) else {
                            return false;
                        };
                        *slot = Some(self.env.checked_type(t));
                    }
                    let Some(args) = args.into_iter().collect::<Option<Vec<_>>>() else {
                        return false;
                    };
                    if !super::intrinsics::valid(
                        op,
                        &args,
                        self.env.checked_type(t),
                        self.env.is_generic(),
                    ) {
                        return false;
                    }
                } else if let MirCallTarget::Function { id, type_args } = &plan.target {
                    let Some(callee) = self.env.program().functions.get(id.0) else {
                        return false;
                    };
                    let substitutions: Vec<_> = type_args
                        .iter()
                        .map(|t| self.env.checked_type(t).clone())
                        .collect();
                    let instantiate = |ty: &Type| {
                        let t = ty.substitute(&substitutions);
                        if substitutions.is_empty() {
                            t
                        } else {
                            t.normalize(self.env.program(), &Default::default())
                        }
                    };
                    let params: Vec<_> = callee
                        .params
                        .iter()
                        .map(|p| (p.intent, instantiate(&p.ty)))
                        .collect();
                    if !valid_args(&params, &instantiate(&callee.call_type())) {
                        return false;
                    }
                } else if let MirCallTarget::DynMethod { slot, params, .. } = &plan.target {
                    let params = params
                        .iter()
                        .map(|(intent, t)| (*intent, self.env.checked_type(t).clone()))
                        .collect::<Vec<_>>();
                    if *slot == 0
                        || params.is_empty()
                        || !valid_args(&params, self.env.checked_type(t))
                    {
                        return false;
                    }
                } else if let MirCallTarget::Erase(kind) = &plan.target {
                    let [arg] = plan.args.as_ref() else {
                        return false;
                    };
                    let actual = match ty(arg.value) {
                        MirTy::Value(t) | MirTy::PlaceRef(t) => self.env.checked_type(t),
                        _ => return false,
                    };
                    let ret = self.env.checked_type(t);
                    use crate::mir::ErasureKind;
                    let valid = match (ret, kind) {
                        (Type::ScopedCallback(want), ErasureKind::Reborrow) => {
                            P::IS_SPECIALIZED
                                && matches!(actual, Type::ScopedCallback(sig) if want.accepts(sig))
                        }
                        (Type::ScopedCallback(_), ErasureKind::Native(_)) => {
                            P::IS_SPECIALIZED
                                && (matches!(actual, Type::Tuple(_) | Type::FnPointer(_))
                                    || actual.boxed_callable().is_some())
                        }
                        _ => {
                            (matches!(ret, Type::Dyn(_))
                                || self.symbolic(ret)
                                || ret.is_erased_box() && matches!(actual, Type::Box(_)))
                                && (!matches!(kind, ErasureKind::Reborrow)
                                    || actual.is_erased_box()
                                    || matches!(actual, Type::Dyn(_))
                                    || self.symbolic(actual))
                        }
                    };
                    if arg.parameter != 0 || !valid {
                        return false;
                    }
                } else if let MirCallTarget::Callable { callee, direct } = &plan.target {
                    let valid = match (direct, val(*callee)) {
                        (Some(id), Some(Type::Tuple(fields))) => {
                            let Some(function) = self.env.program().functions.get(id.0) else {
                                return false;
                            };
                            let Some(explicit) = function.params.get(fields.len()..) else {
                                return false;
                            };
                            let environment = match b.values[*callee].kind {
                                ValueKind::Inst { block, inst } => b.blocks[block]
                                    .instructions
                                    .iter()
                                    .find(|i| i.id == inst)
                                    .and_then(|i| match i.kind {
                                        InstKind::MakeEnvironment(id) => Some(&s.environments[id]),
                                        _ => None,
                                    }),
                                ValueKind::BlockParam { .. } => None,
                            };
                            for (index, (field, p)) in
                                fields.iter().zip(&function.params).enumerate()
                            {
                                if *field != Type::CaptureAddress {
                                    if field != &p.ty {
                                        return false;
                                    }
                                    continue;
                                }
                                if let Some(env) = environment {
                                    let Some(capture) = env.captures.get(index) else {
                                        return false;
                                    };
                                    if !matches!(ty(capture.value), MirTy::PlaceRef(t) | MirTy::Value(t) if self.env.checked_type(t) == &p.ty)
                                    {
                                        return false;
                                    }
                                } else if p.intent == crate::checked::ParamIntent::Take {
                                    return false;
                                }
                            }
                            let params: Vec<_> =
                                explicit.iter().map(|p| (p.intent, p.ty.clone())).collect();
                            valid_args(&params, &function.call_type())
                        }
                        (
                            None,
                            Some(
                                Type::FnPointer(sig)
                                | Type::Callable(sig)
                                | Type::ScopedCallback(sig),
                            ),
                        ) => valid_args(&sig.params, &sig.result),
                        (None, Some(t)) if t.boxed_callable().is_some() => {
                            let sig = t.indirect_signature();
                            valid_args(&sig.params, &sig.result)
                        }
                        (_, Some(t)) if self.symbolic(t) => true,
                        (None, Some(Type::Closure(shape))) => {
                            valid_args(&shape.signature.params, &shape.signature.result)
                        }
                        _ => false,
                    };
                    if !valid {
                        return false;
                    }
                }
                if self.env.is_void(t) {
                    result.is_none()
                } else {
                    out == Some(self.env.checked_type(t))
                }
            }
            InstKind::MakeEnvironment(id) => {
                out == Some(self.env.checked_type(&s.environments[*id].env_ty))
            }
            InstKind::Aggregate(_, args) => out.is_some() && args.iter().all(|v| val(*v).is_some()),
            InstKind::Project { base, .. } => out.is_some() && val(*base).is_some(),
            InstKind::Device(crate::mir::DeviceInst::Barrier { .. }) => result.is_none(),
            InstKind::Device(
                crate::mir::DeviceInst::GlobalLaneId | crate::mir::DeviceInst::TotalLanes,
            ) => out == Some(&Type::Int),
            // Checked against their route signatures in the pending verifier.
            InstKind::BeginExit { .. }
            | InstKind::PrepareCrossing { .. }
            | InstKind::ForwardPending { .. }
            | InstKind::ExtractPendingPayload { .. } => true,
        }
    }
}
