//! Operational restrictions over checked bodies. Portable CPU code must
//! additionally bound execution and traps. Purity instead restricts the
//! observable inputs, writes and cleanup of each invocation.

use super::*;
use crate::mir::{
    self, InstKind as I, MirBuiltinOp as Builtin, MirCallTarget as Target, Terminator,
};
type Body = mir::Body<Type, mir::Generic>;

use crate::checked::types::{enum_payload_types, find_matching_impl};

pub(super) fn check_portable(
    program: &CheckedProgram,
    callbacks: &[compute::Callback],
    bounds: &mut lane_bounds::Proofs,
) -> Result<BTreeSet<FnId>> {
    let mut pending = program
        .portable_functions
        .iter()
        // Device-specific uses have a separate checked operational ceiling.
        .filter(|id| !program.gpu.device_functions.contains(id))
        .copied()
        .collect::<Vec<_>>();
    for callback in callbacks {
        pending.push(callback.function);
        pending.extend(&callback.preparation_calls);
    }
    let mut visited = BTreeSet::new();
    let mut remaining = BTreeMap::new();
    let mut callers: BTreeMap<FnId, Vec<FnId>> = BTreeMap::new();
    let mut ready = Vec::new();
    while let Some(id) = pending.pop() {
        if !visited.insert(id) {
            continue;
        }
        let function = &program.functions[id.0];
        let mut ceiling = Ceiling {
            program,
            env: &function.generics,
            limit: Limit::Portable,
            calls: BTreeSet::new(),
        };
        let body = &program.mir.functions[&id].0;
        for local in body.locals.iter().filter(|l| l.checked_local.is_some()) {
            ceiling.storage(&local.ty, body.source.span(local.origin))?;
        }
        ceiling.storage(&body.return_ty, function.span)?;
        ceiling.scan(body, Some(bounds.for_function(id, body)))?;
        remaining.insert(id, ceiling.calls.len());
        if ceiling.calls.is_empty() {
            ready.push(id);
        }
        for callee in ceiling.calls {
            pending.push(callee);
            callers.entry(callee).or_default().push(id);
        }
    }
    while let Some(id) = ready.pop() {
        remaining.remove(&id);
        for caller in callers.remove(&id).unwrap_or_default() {
            let count = remaining
                .get_mut(&caller)
                .expect("unresolved portable caller");
            *count -= 1;
            if *count == 0 {
                ready.push(caller);
            }
        }
    }
    if let Some((&id, _)) = remaining.first_key_value() {
        return Err(outside(
            program.functions[id.0].span,
            "recursive calls require a portable bound on recursion",
        ));
    }
    Ok(visited)
}

/// Resolve a bounded callable at its use site. The closure's identity is part
/// of its checked type, but an ordinary function pointer place erases that identity.
pub(super) fn portable_callback(
    program: &CheckedProgram,
    env: &GenericParams,
    expr: &CheckedExpr,
) -> Result<(FnId, BTreeSet<FnId>)> {
    let function = callable(program, expr)?;
    let mut ceiling = Ceiling {
        program,
        env,
        limit: Limit::Portable,
        calls: BTreeSet::new(),
    };
    if !matches!(expr.kind, CheckedExprKind::FunctionAddress(..)) {
        ceiling.expr(expr)?;
    }
    Ok((function, ceiling.calls))
}

fn callable(program: &CheckedProgram, expr: &CheckedExpr) -> Result<FnId> {
    match (&expr.ty, &expr.kind) {
        (_, CheckedExprKind::FunctionAddress(id, _)) if program.portable_functions.contains(id) => {
            Ok(*id)
        }
        (Type::Closure(shape), _)
            if shape.signature.owned || program.portable_functions.contains(&shape.function) =>
        {
            Ok(shape.function)
        }
        _ => Err(outside(
            expr.span,
            "expected a portable fn value or a checked owned portable closure",
        )),
    }
}

fn captures(program: &CheckedProgram, env: &GenericParams, shape: &ClosureShape) -> Result<()> {
    for (i, (formation, ty)) in shape.fields.iter().enumerate() {
        if !matches!(formation, Acquisition::Copy | Acquisition::Move)
            || !transfer::facts(program, env, ty).transfer
        {
            return Err(outside(
                program.functions[shape.function.0].params[i].span,
                "portable callback captures must be owned Transfer values",
            ));
        }
    }
    Ok(())
}

/// Restricted declarations are roots. Private direct callees inherit the
/// obligation without acquiring a new exported guarantee. Recursion is
/// allowed: visit each reachable body once, including every outgoing edge.
pub(super) fn check_actions(
    program: &CheckedProgram,
    bounds: &mut lane_bounds::Proofs,
) -> Result<BTreeSet<FnId>> {
    let mut pending = program
        .action_bounds
        .keys()
        .map(|id| (*id, *id))
        .collect::<Vec<_>>();
    let mut checked = BTreeSet::new();
    while let Some((id, root)) = pending.pop() {
        if !checked.insert(id) {
            continue;
        }
        let function = &program.functions[id.0];
        let mut ceiling = Ceiling {
            program,
            env: &function.generics,
            limit: match program.action_bounds.get(&id) {
                Some(ActionBound::Via(i)) => Limit::Via(function.params[*i].local),
                _ => Limit::Pure,
            },
            calls: BTreeSet::new(),
        };
        ceiling.action_body(id, function, bounds).map_err(|error| {
            if id == root {
                return error;
            }
            let caller = &program.functions[root.0];
            error.hint(format!(
                "Private helper `{}` must preserve the action restriction on `{}`.",
                function.name, caller.name
            ))
        })?;
        pending.extend(ceiling.calls.into_iter().map(|callee| (callee, root)));
    }
    Ok(checked)
}

#[derive(Clone, Copy, PartialEq)]
enum Limit {
    Portable,
    Pure,
    Via(LocalId),
}

struct Ceiling<'a> {
    limit: Limit,
    program: &'a CheckedProgram,
    env: &'a GenericParams,
    calls: BTreeSet<FnId>,
}

impl Ceiling<'_> {
    // Lending a bare input does not run its destructor. Owned parameters,
    // locals and call results still go through storage, even for these types.
    fn lendable(&self, ty: &Type) -> bool {
        match ty {
            Type::Param(_) => true,
            Type::Struct(id, _) => !self.program.structs[id.0].is_view,
            Type::Box(elem) => matches!(elem.as_ref(), Type::Callable(_)),
            _ => false,
        }
    }

    fn contains_mut_view(&self, ty: &Type) -> bool {
        let ty = ty.normalize(self.program, self.env);
        match &ty {
            Type::MutSpan(_) | Type::Mut(_) => true,
            Type::Array { elem, .. }
            | Type::Span(elem)
            | Type::Range(elem)
            | Type::Option(elem)
            | Type::Box(elem) => self.contains_mut_view(elem),
            Type::Tuple(items) => items.iter().any(|t| self.contains_mut_view(t)),
            Type::Result { ok, err } => self.contains_mut_view(ok) || self.contains_mut_view(err),
            Type::Struct(id, args) => self.program.structs[id.0]
                .fields
                .iter()
                .any(|f| self.contains_mut_view(&f.ty.substitute(args))),
            Type::Enum(id, args) => enum_payload_types(&self.program.enums[id.0], args)
                .iter()
                .any(|t| self.contains_mut_view(t)),
            _ => false,
        }
    }

    fn action_body(
        &mut self,
        id: FnId,
        function: &CheckedFunction,
        bounds: &mut lane_bounds::Proofs,
    ) -> Result<()> {
        let capture_count = function.closure.as_ref().map_or(0, |ctx| ctx.capture_count);
        let allow_explicit_mut = self.limit == Limit::Pure;
        for (index, param) in function.params.iter().enumerate() {
            let is_capture = index < capture_count;
            if param.intent.access() == ParamIntent::Mut && (!allow_explicit_mut || is_capture) {
                return Err(invalid(
                    param.span,
                    if is_capture {
                        "a pure closure cannot mutate a captured place"
                    } else {
                        "an action restriction cannot grant mutable caller access"
                    },
                ));
            }
            if is_capture && self.contains_mut_view(&param.ty) {
                return Err(invalid(
                    param.span,
                    "a pure closure cannot capture mutable caller storage",
                ));
            }
            if param.intent.access() != ParamIntent::Read || !self.lendable(&param.ty) {
                self.storage(&param.ty, param.span)?;
            }
        }
        let body = &self.program.mir.functions[&id].0;
        // An explicit or_trap remains an action unless proven unreachable.
        let checks = body
            .semantics
            .calls
            .iter()
            .any(|call| {
                matches!(
                    call.target,
                    Target::Builtin(Builtin::Checked(BuiltinOp::Simd(SimdOp::ExactOrTrap)))
                )
            })
            .then(|| bounds.for_function(id, body));
        self.scan(body, checks)?;
        for local in body.locals.iter() {
            if local.checked_local.is_some() && !matches!(local.kind, mir::LocalKind::Param { .. })
            {
                self.storage(&local.ty, body.source.span(local.origin))?;
            }
        }
        self.storage(&body.return_ty, function.span)
    }

    fn storage(&self, ty: &Type, span: Span) -> Result<()> {
        let ty = ty.normalize(self.program, self.env);
        match &ty {
            Type::Never | Type::Mask(_) => Ok(()),
            Type::MutSpan(_) if matches!(self.limit, Limit::Via(_)) => Err(invalid(
                span,
                "mutable range access has no checked action contract",
            )),
            Type::Array { elem, .. }
            | Type::Span(elem)
            | Type::MutSpan(elem)
            | Type::Range(elem)
            | Type::Option(elem) => self.storage(elem, span),
            Type::Simd(lane, _) if self.limit != Limit::Portable => self.storage(lane, span),
            Type::Tuple(items) => items.iter().try_for_each(|ty| self.storage(ty, span)),
            Type::Result { ok, err } => {
                self.storage(ok, span)?;
                self.storage(err, span)
            }
            // Only value types whose construction, comparison and release
            // have no implicit user actions are admitted here.
            Type::Callable(sig) if self.limit != Limit::Portable && !sig.owned => Ok(()),
            Type::Void | Type::Bool | Type::F32 | Type::F64 | Type::Str | Type::Index(_)
                if self.limit != Limit::Portable =>
            {
                Ok(())
            }
            _ if self.limit != Limit::Portable
                && (ty.integer_bounds().is_some()
                    || (self.limit == Limit::Pure
                        && matches!(ty, Type::Param(_))
                        && ty.implements_trait(
                            self.program,
                            self.env,
                            &io::trait_ref(self.program.builtins.copy_trait),
                        ))) =>
            {
                Ok(())
            }
            Type::Closure(shape) if self.limit == Limit::Portable => {
                captures(self.program, self.env, shape)
            }
            _ if self.limit == Limit::Portable
                && transfer::facts(self.program, self.env, &ty).transfer =>
            {
                Ok(())
            }
            // Local value storage need not have a padding-free transfer
            // representation, but its fields and implicit cleanup still fit
            // the ceiling.
            Type::Struct(id, args)
                if !self.program.structs[id.0].is_view
                    && !ownership::may_have_custom_drop(self.program, self.env, &ty) =>
            {
                self.program.structs[id.0]
                    .fields
                    .iter()
                    .try_for_each(|f| self.storage(&f.ty.substitute(args), span))
            }
            Type::Enum(id, args)
                if (self.limit == Limit::Portable || !self.program.enums[id.0].is_view)
                    && !ownership::may_have_custom_drop(self.program, self.env, &ty) =>
            {
                enum_payload_types(&self.program.enums[id.0], args)
                    .iter()
                    .try_for_each(|ty| self.storage(ty, span))
            }
            _ if self.limit != Limit::Portable => Err(invalid(
                span,
                format!(
                    "{} has no checked pure storage and cleanup contract",
                    ty.display_in(self.program, self.env)
                ),
            )),
            _ => Err(outside(
                span,
                "type has no supported portable storage or cleanup",
            )),
        }
    }

    fn unsupported(&self, span: Span) -> Diagnostic {
        if self.limit == Limit::Portable {
            outside(
                span,
                "operation is not supported by the portable CPU ceiling",
            )
        } else {
            invalid(span, "operation has no checked action contract")
        }
    }

    fn scan(&mut self, b: &Body, checks: Option<&lane_bounds::Checks>) -> Result<()> {
        use mir::{ObligationOp as Effect, PlaceProjection as P};
        let t = &b.semantics;
        let origins = &t.provenance;
        let portable = self.limit == Limit::Portable;
        if let Some(&span) = origins.unsafe_sites.first() {
            return Err(if portable {
                outside(span, "unsafe blocks are not portable")
            } else {
                invalid(span, "unsafe block has no pure contract")
            });
        }
        if let Some(&span) = origins.scopes.first() {
            return Err(self.unsupported(span));
        }
        if portable && let mir::Structure::Structured(tree) = &b.structure {
            for (bb, origin) in &origins.loops {
                if !origin.bounded_range
                    && !matches!(
                        tree.markers[bb],
                        mir::Region::Loop {
                            bound: mir::LoopBound::Comptime(_),
                            ..
                        }
                    )
                {
                    return Err(outside(origin.span, "loop has no checked portable bound"));
                }
            }
        }
        let index = |v, proven: bool| {
            if portable && !proven {
                Err(outside(
                    b.source.span(b.values[v].origin),
                    "portable indexing needs a checked bound",
                ))
            } else {
                Ok(())
            }
        };
        let place = |id, span| {
            for projection in &b.places[id].projections {
                match projection {
                    P::Index {
                        index: v,
                        proven_in_bounds,
                    } => index(*v, *proven_in_bounds)?,
                    P::Field(_) | P::VariantPayload { .. } | P::DerefPlaceRef => (),
                    _ => return Err(outside(span, "projection is not portable")),
                }
            }
            Ok(())
        };
        // MIR evaluates operands first. Diagnose the consuming call or
        // unproved index before any temporary storage or index arithmetic.
        for block in b.blocks.iter() {
            for inst in &block.instructions {
                let span = b.source.span(inst.origin);
                if let Some(check) = checks.and_then(|c| c.get(&inst.id)) {
                    if portable {
                        check.as_ref().map_err(|why| {
                            invalid(
                                span,
                                format!("possible arithmetic trap in portable fn: {why}"),
                            )
                        })?;
                    } else if check.is_err() && matches!(inst.kind, I::Call(_)) {
                        return Err(self.action_error(span));
                    }
                    continue;
                }
                match inst.kind {
                    I::Call(id) => self.mir_call(b, &t.calls[id], span)?,
                    I::LoadIndex {
                        base,
                        index: v,
                        proven_in_bounds,
                    } => {
                        place(base, span)?;
                        index(v, proven_in_bounds)?;
                    }
                    I::StoreIndex {
                        index: v,
                        proven_in_bounds,
                        ..
                    } => index(v, proven_in_bounds)?,
                    I::Store(id) => {
                        let store = &t.stores[id];
                        if let mir::StoreTarget::Place(p) = store.target {
                            place(p, span)?;
                        }
                        if let Some(op) = store.op {
                            self.binary(
                                op,
                                b.operand_ty(store.value),
                                origins.assignments.get(&id).copied().unwrap_or(span),
                            )?;
                        }
                    }
                    I::AddressOf(p) | I::MakeSpan { place: p, .. } => place(p, span)?,
                    I::Acquire(a) => place(t.accesses[a].place, span)?,
                    I::Effect(Effect::ReportError { .. }) if !portable => {
                        return Err(invalid(span, "implicit error reporting is not pure"));
                    }
                    I::MakeEnvironment(_) if !portable => return Err(self.unsupported(span)),
                    I::Spawn { .. } | I::JoinTask(_) | I::Device(_) => {
                        return Err(self.unsupported(span));
                    }
                    _ => (),
                }
            }
            match block.terminator {
                Terminator::OpenAccessor(id) => return Err(self.unsupported(origins.opens[&id])),
                Terminator::Yield { address, .. } => {
                    return Err(outside(
                        b.source.span(b.values[address].origin),
                        "yielding accessors are not supported in portable code",
                    ));
                }
                Terminator::Trap(id) => {
                    let span = b.source.span(t.traps[id].origin);
                    return Err(if portable {
                        outside(span, "call is not a checked nontrapping portable operation")
                    } else {
                        self.action_error(span)
                    });
                }
                Terminator::Checked { operation, .. } if portable => {
                    let op = &t.checked_ops[operation];
                    let span = b.source.span(op.origin);
                    match op.kind {
                        mir::CheckedOpKind::Binary(bin) => {
                            self.binary(bin, b.operand_ty(op.operands[0]), span)?
                        }
                        mir::CheckedOpKind::Negate => {
                            return Err(outside(span, "integer negation may trap"));
                        }
                        _ => return Err(self.unsupported(span)),
                    }
                }
                _ => (),
            }
        }
        for inst in b.blocks.iter().flat_map(|block| &block.instructions) {
            let Some(v) = inst.result else { continue };
            let span = b.source.span(inst.origin);
            match inst.kind {
                I::Unary(UnaryOp::Negate, a) if portable && !floating(b.operand_ty(a)) => {
                    return Err(outside(span, "integer negation may trap"));
                }
                I::Binary(op, a, _)
                    if !origins.range_steps.contains(&v)
                        && !checks.is_some_and(|c| c.contains_key(&inst.id)) =>
                {
                    self.binary(op, b.operand_ty(a), span)?;
                }
                I::Constant(id)
                    if portable
                        && matches!(
                            t.constants[id].value,
                            mir::MirConstantValue::FunctionAddress { .. }
                        ) =>
                {
                    // Immediate callees were checked at the call site.
                    if t.calls
                        .iter()
                        .any(|c| matches!(c.target, Target::Callable { callee, .. } if callee == v))
                    {
                        continue;
                    }
                }
                _ => (),
            }
            if let Some(ty) = b.values[v].ty.as_value() {
                let loan = !portable
                    && self.lendable(ty)
                    && b.operand_place(v).is_some_and(|p| p.projections.is_empty());
                if !loan {
                    self.storage(ty, span)?;
                }
            }
        }
        Ok(())
    }

    fn action_error(&self, span: Span) -> Diagnostic {
        invalid(
            span,
            match self.limit {
                Limit::Via(_) => "via permits only pure calls and the named callback",
                _ => "pure fn requires a pure contract for this call",
            },
        )
    }
    fn mir_call(&mut self, b: &Body, call: &mir::CallPlan<Type>, span: Span) -> Result<()> {
        if self.limit == Limit::Portable {
            match &call.target {
                Target::Function { id, .. } if self.program.portable_functions.contains(id) => {
                    self.calls.insert(*id);
                }
                Target::TraitMethod {
                    trait_id,
                    method_index,
                    receiver_ty,
                    trait_args,
                    ..
                } => self.trait_call(*trait_id, *method_index, receiver_ty, trait_args, span)?,
                Target::Callable { callee, .. } => {
                    let function = match (b.operand_ty(*callee), b.definition(*callee)) {
                        (Type::Closure(shape), _)
                            if shape.signature.owned
                                || self.program.portable_functions.contains(&shape.function) =>
                        {
                            Some(shape.function)
                        }
                        (_, Some(I::Constant(c))) => match b.semantics.constants[*c].value {
                            mir::MirConstantValue::FunctionAddress { id, .. }
                                if self.program.portable_functions.contains(&id) =>
                            {
                                Some(id)
                            }
                            _ => None,
                        },
                        _ => None,
                    };
                    self.calls.insert(function.ok_or_else(|| {
                        outside(
                            b.source.span(b.values[*callee].origin),
                            "expected a portable fn value or a checked owned portable closure",
                        )
                    })?);
                }
                Target::Builtin(Builtin::Checked(op))
                    if total_builtin(op, call.args.first().map(|a| b.operand_ty(a.value))) => {}
                _ => {
                    return Err(outside(
                        span,
                        "call is not a checked nontrapping portable operation",
                    ));
                }
            }
            return Ok(());
        }
        let forwarded = |v| {
            b.operand_place(v).is_some_and(|p| {
                p.projections.is_empty()
                    && b.locals[p.root]
                        .checked_local
                        .is_some_and(|id| self.limit == Limit::Via(id))
            })
        };
        match &call.target {
            Target::Function { id, .. } => {
                let f = &self.program.functions[id.0];
                let permitted = match self.program.action_bounds.get(id) {
                    Some(ActionBound::Pure) => true,
                    Some(ActionBound::Via(i)) => call
                        .args
                        .iter()
                        .any(|arg| arg.parameter == *i && forwarded(arg.value)),
                    None => !f.is_pub,
                };
                if !permitted || f.is_builtin || f.boundary != FunctionBoundary::Safe {
                    return Err(invalid(
                        span,
                        format!(
                            "call to `{}` does not satisfy the declared action restriction",
                            f.name
                        ),
                    ));
                }
                // Explicitly restricted callees are checked as independent roots.
                if !self.program.action_bounds.contains_key(id) {
                    self.calls.insert(*id);
                }
            }
            Target::Callable { callee, .. } if forwarded(*callee) => (),
            Target::Callable { callee, .. }
                if match b.operand_ty(*callee) {
                    Type::Callable(sig) | Type::FnPointer(sig) => sig.effects.pure,
                    Type::Closure(shape) => shape.signature.effects.pure,
                    ty => ty.boxed_callable().is_some_and(|sig| sig.effects.pure),
                } => {}
            Target::Builtin(Builtin::Checked(BuiltinOp::Simd(SimdOp::ExactOrTrap))) => {
                return Err(self.action_error(span));
            }
            Target::Builtin(Builtin::Checked(
                BuiltinOp::Len
                | BuiltinOp::IsEmpty
                | BuiltinOp::Get
                | BuiltinOp::Span
                | BuiltinOp::SpanMut
                | BuiltinOp::SpanInspect
                | BuiltinOp::MutView
                | BuiltinOp::MutTarget
                | BuiltinOp::Drop
                | BuiltinOp::Min
                | BuiltinOp::Max
                | BuiltinOp::Integer(_)
                | BuiltinOp::ParseNumber
                | BuiltinOp::ToBits
                | BuiltinOp::FromBits
                | BuiltinOp::MulAdd
                | BuiltinOp::SimdPreferredWidth(_)
                | BuiltinOp::Simd(_)
                | BuiltinOp::Math(_),
            )) => (),
            _ => return Err(self.action_error(span)),
        }
        Ok(())
    }

    // Callback preparation runs during expression checking, before MIR exists.
    fn block(&mut self, block: &CheckedBlock) -> Result<()> {
        for statement in &block.statements {
            match statement {
                CheckedStmt::Bind {
                    value, otherwise, ..
                } => {
                    self.expr(value)?;
                    if let Some(otherwise) = otherwise {
                        self.block(otherwise)?;
                    }
                }
                CheckedStmt::Assign { place, op, value } => {
                    self.place(place)?;
                    if let Some(op) = op {
                        self.binary(*op, &place.ty, place.span)?;
                    }
                    self.expr(value)?;
                }
                CheckedStmt::Defer(_, value) | CheckedStmt::Expression(value) => {
                    self.expr(value)?
                }
                CheckedStmt::Yield(e) | CheckedStmt::YieldIfPresent(e) => {
                    return Err(outside(
                        e.span,
                        "yielding accessors are not supported in portable code",
                    ));
                }
            }
        }
        self.optional(block.tail.as_deref())
    }

    fn portable_call(
        &mut self,
        target: &CallTarget,
        args: &[CheckedArgument],
        span: Span,
    ) -> Result<()> {
        match target {
            CallTarget::Function(id, _) if self.program.portable_functions.contains(id) => {
                self.calls.insert(*id);
            }
            CallTarget::TraitMethod {
                trait_id,
                method_index,
                receiver_ty,
                trait_args,
                ..
            } => {
                self.trait_call(*trait_id, *method_index, receiver_ty, trait_args, span)?;
            }
            CallTarget::Callable { callee, .. } => {
                let id = callable(self.program, callee)?;
                self.calls.insert(id);
                if !matches!(callee.kind, CheckedExprKind::FunctionAddress(..)) {
                    self.expr(callee)?;
                }
            }
            CallTarget::Builtin(op) if total_builtin(op, args.first().map(|a| &a.value.ty)) => (),
            _ => {
                return Err(outside(
                    span,
                    "call is not a checked nontrapping portable operation",
                ));
            }
        }
        Ok(())
    }

    fn expr(&mut self, expr: &CheckedExpr) -> Result<()> {
        use CheckedExprKind as C;
        let span = expr.span;
        if self.program.unsafe_blocks.contains(&expr.id) {
            return Err(if self.limit != Limit::Portable {
                invalid(span, "unsafe block has no pure contract")
            } else {
                outside(span, "unsafe blocks are not portable")
            });
        }
        let bare_loan = matches!(&expr.kind, C::Place(p) if p.projections.is_empty())
            && self.lendable(&expr.ty);
        // Diagnose a forbidden call before the type of its temporary.
        if let C::Call(target, args) = &expr.kind {
            self.portable_call(target, args, span)?;
        }
        if self.limit == Limit::Portable || !bare_loan {
            self.storage(&expr.ty, span)?;
        }
        match &expr.kind {
            C::Literal(_) | C::Const(_) | C::ConstParam(_) | C::ConstValue(_) => Ok(()),
            C::Place(place) => self.place(place),
            C::Closure(captures) if self.limit == Limit::Portable => captures
                .iter()
                .try_for_each(|capture| self.expr(&capture.value)),
            C::Block(block) => self.block(block),
            C::Tuple(items) | C::Array(items) => items.iter().try_for_each(|item| self.expr(item)),
            C::Repeat(item, _) => self.expr(item),
            C::Record(_, fields) | C::Variant(_, fields) => {
                fields.iter().try_for_each(|(_, item)| self.expr(item))
            }
            C::Project(value, projection) => {
                self.expr(value)?;
                self.projection(projection, span)
            }
            C::Unary(op, value) => {
                if self.limit == Limit::Portable && *op == UnaryOp::Negate && !floating(&value.ty) {
                    return Err(outside(span, "integer negation may trap"));
                }
                self.expr(value)
            }
            C::Binary(op, left, right) => {
                self.binary(*op, &left.ty, span)?;
                self.expr(left)?;
                self.expr(right)
            }
            C::Range { start, end, .. } => {
                self.optional(start.as_deref())?;
                self.optional(end.as_deref())
            }
            C::Propagate {
                failure: Some(Exit::Report),
                ..
            }
            | C::Transfer {
                exit: Exit::Report, ..
            } if self.limit != Limit::Portable => {
                Err(invalid(span, "implicit error reporting is not pure"))
            }
            C::Propagate { value, .. } => self.expr(value),
            C::Catch(value, arm) => {
                self.expr(value)?;
                self.arm(arm)
            }
            C::Coalesce(left, right) => {
                self.expr(left)?;
                self.expr(right)
            }
            C::If(condition, yes, no) => {
                if let CheckedCondition::Value(e) | CheckedCondition::Let(_, e) = condition.as_ref()
                {
                    self.expr(e)?;
                }
                self.block(yes)?;
                self.optional(no.as_deref())
            }
            C::Match(source, arms) => {
                self.expr(source)?;
                arms.iter().try_for_each(|arm| self.arm(arm))
            }
            C::Loop(_, head, body) => {
                match head.as_ref() {
                    CheckedLoopHead::Loop if self.limit != Limit::Portable => (),
                    CheckedLoopHead::For(_, source) if self.limit != Limit::Portable => {
                        self.expr(source)?
                    }
                    CheckedLoopHead::While(condition) | CheckedLoopHead::Cursor(condition)
                        if self.limit != Limit::Portable =>
                    {
                        if let CheckedCondition::Value(e) | CheckedCondition::Let(_, e) = condition
                        {
                            self.expr(e)?;
                        }
                    }
                    CheckedLoopHead::ComptimeFor(_, range) if self.limit != Limit::Portable => {
                        self.expr(range)?
                    }
                    CheckedLoopHead::ComptimeFor(..) => (),
                    CheckedLoopHead::For(_, range)
                        if matches!(range.kind, C::Range { end: Some(_), .. }) =>
                    {
                        self.expr(range)?
                    }
                    _ => return Err(outside(span, "loop has no checked portable bound")),
                }
                self.block(body)
            }
            C::Transfer { value, .. } => self.optional(value.as_deref()),
            C::Call(.., args) => args.iter().try_for_each(|arg| self.expr(&arg.value)),
            _ if self.limit != Limit::Portable => {
                Err(invalid(span, "operation has no checked action contract"))
            }
            _ => Err(outside(
                span,
                "operation is not supported by the portable CPU ceiling",
            )),
        }
    }

    fn trait_call(
        &mut self,
        id: TraitId,
        index: usize,
        recv: &Type,
        args: &[Type],
        span: Span,
    ) -> Result<()> {
        let method = &self.program.traits[id.0].methods[index];
        let witness = |imp: &CheckedImpl| {
            imp.methods
                .iter()
                .find(|(name, _)| *name == method.name)
                .map(|(_, id)| *id)
                .or(method.default_body)
                .expect("checked trait witness")
        };
        let abstract_dispatch = recv.has_generic()
            || matches!(recv, Type::Opaque(..))
            || args.iter().any(Type::has_generic);
        if !abstract_dispatch {
            if let Some((imp, _)) = find_matching_impl(self.program, self.env, id, recv, args) {
                let selected = witness(&self.program.impls[imp.0]);
                if self.program.portable_functions.contains(&selected) {
                    self.calls.insert(selected);
                    return Ok(());
                }
            }
        } else if method.portable.is_some() {
            // Abstract dispatch is bounded by the checked package graph. Check
            // even possible edges to default/impl methods for recursion.
            self.calls.extend(
                self.program
                    .impls
                    .iter()
                    .filter(|imp| imp.trait_ref.trait_id == id)
                    .map(witness),
            );
            return Ok(());
        }
        Err(outside(
            span,
            "trait call does not have a checked portable witness",
        ))
    }

    fn optional(&mut self, expression: Option<&CheckedExpr>) -> Result<()> {
        expression.map_or(Ok(()), |expr| self.expr(expr))
    }

    fn arm(&mut self, arm: &CheckedArm) -> Result<()> {
        self.optional(arm.guard.as_ref())?;
        self.expr(&arm.body)
    }

    fn place(&mut self, place: &CheckedPlace) -> Result<()> {
        place
            .projections
            .iter()
            .try_for_each(|projection| self.projection(projection, place.span))
    }

    fn projection(&mut self, projection: &Projection, span: Span) -> Result<()> {
        match projection {
            Projection::Field(_) => Ok(()),
            Projection::Index(index)
                if self.limit != Limit::Portable
                    || self.program.proven_indexes.contains(&index.id) =>
            {
                self.expr(index)
            }
            Projection::Index(index) => Err(outside(
                index.span,
                "portable indexing needs a checked bound",
            )),
            _ => Err(outside(span, "projection is not portable")),
        }
    }

    fn binary(&self, op: BinaryOp, operand: &Type, span: Span) -> Result<()> {
        if self.limit != Limit::Portable {
            return Ok(());
        }
        use BinaryOp::*;
        match op {
            Eq | Ne | Lt | Le | Gt | Ge | BitAnd | BitOr | BitXor | And | Or => Ok(()),
            Add | Sub | Mul | Div if floating(operand) => Ok(()),
            Add | Mul
                if operand.implements_trait(
                    self.program,
                    self.env,
                    &io::trait_ref(self.program.builtins.real_trait),
                ) =>
            {
                Ok(())
            }
            _ => Err(outside(span, "checked integer arithmetic may trap")),
        }
    }
}

fn floating(ty: &Type) -> bool {
    let lane = match ty {
        Type::Simd(lane, _) => lane,
        _ => ty,
    };
    matches!(lane, Type::F32 | Type::F64)
}

fn total_builtin(op: &BuiltinOp, first: Option<&Type>) -> bool {
    use BuiltinOp::*;
    match op {
        IndexNew
        | IndexWiden
        | Min
        | Max
        | Integer(_)
        | ToBits
        | FromBits
        | MulAdd
        | Len
        | IsEmpty
        | Span
        | SpanMut
        | MutView
        | MutTarget
        | Drop
        | Get
        | SpanInspect
        | SimdPreferredWidth(_) => true,
        Simd(SimdOp::ReduceSum) => first.is_some_and(floating),
        Simd(
            SimdOp::ExactOrTrap
            | SimdOp::Load
            | SimdOp::Store
            | SimdOp::LoadOr
            | SimdOp::LoadPartial
            | SimdOp::MaskedLoad
            | SimdOp::MaskedStore,
        ) => false,
        Simd(_) => true,
        _ => false,
    }
}

fn outside(span: Span, message: &str) -> Diagnostic {
    invalid(span, format!("{message} in portable fn"))
}
