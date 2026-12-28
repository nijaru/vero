//! Operational restrictions over checked bodies. Portable CPU code must
//! additionally bound execution and traps. Purity instead restricts the
//! observable inputs, writes and cleanup of each invocation.

use super::*;

use crate::checked::types::{enum_payload_types, find_matching_impl};

pub(super) fn check_portable(
    program: &CheckedProgram,
    callbacks: &[compute::Callback],
) -> Result<()> {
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
        for local in &function.locals {
            ceiling.storage(&local.ty, local.span)?;
        }
        ceiling.storage(&function.call_type(), function.span)?;
        ceiling.block(&function.body)?;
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
    Ok(())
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
pub(super) fn check_actions(program: &CheckedProgram) -> Result<()> {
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
        ceiling.action_body(function).map_err(|error| {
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
    Ok(())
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

    fn action_body(&mut self, function: &CheckedFunction) -> Result<()> {
        for param in &function.params {
            if param.intent.access() == ParamIntent::Mut {
                return Err(invalid(
                    param.span,
                    "an action restriction cannot grant mutable caller access",
                ));
            }
            if param.intent.access() != ParamIntent::Read || !self.lendable(&param.ty) {
                self.storage(&param.ty, param.span)?;
            }
        }
        self.block(&function.body)?;
        for (index, local) in function.locals.iter().enumerate() {
            if !function.params.iter().any(|p| p.local.0 == index) {
                self.storage(&local.ty, local.span)?;
            }
        }
        self.storage(&function.call_type(), function.span)
    }

    fn storage(&self, ty: &Type, span: Span) -> Result<()> {
        let ty = ty.normalize(self.program, self.env);
        match &ty {
            Type::Never | Type::Mask(_) => Ok(()),
            Type::MutSpan(_) if self.limit != Limit::Portable => Err(invalid(
                span,
                "mutable range access has no checked action contract",
            )),
            Type::Array { elem, .. }
            | Type::Span(elem)
            | Type::MutSpan(elem)
            | Type::Range(elem)
            | Type::Option(elem) => self.storage(elem, span),
            Type::Tuple(items) => items.iter().try_for_each(|ty| self.storage(ty, span)),
            Type::Result { ok, err } => {
                self.storage(ok, span)?;
                self.storage(err, span)
            }
            // Only value types whose construction, comparison and release
            // have no implicit user actions are admitted here.
            Type::Callable(sig) if self.limit != Limit::Portable && !sig.owned => Ok(()),
            Type::Void | Type::Bool | Type::Str | Type::Index(_)
                if self.limit != Limit::Portable =>
            {
                Ok(())
            }
            _ if self.limit != Limit::Portable && ty.integer_bounds().is_some() => Ok(()),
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

    fn forwarded(&self, expr: &CheckedExpr) -> bool {
        matches!(&expr.kind, CheckedExprKind::Place(p)
            if p.projections.is_empty() && self.limit == Limit::Via(p.root))
    }

    fn action_call(
        &mut self,
        target: &CallTarget,
        args: &[CheckedArgument],
        span: Span,
    ) -> Result<()> {
        match target {
            CallTarget::Function(id, _) => {
                let f = &self.program.functions[id.0];
                let permitted = match self.program.action_bounds.get(id) {
                    Some(ActionBound::Pure) => true,
                    Some(ActionBound::Via(i)) => args
                        .iter()
                        .any(|arg| arg.parameter == *i && self.forwarded(&arg.value)),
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
            CallTarget::Callable { callee, .. } if self.forwarded(callee) => (),
            CallTarget::Callable {
                callee, signature, ..
            } if signature.effects.pure => self.expr(callee)?,
            CallTarget::Builtin(
                BuiltinOp::Len
                | BuiltinOp::IsEmpty
                | BuiltinOp::Get
                | BuiltinOp::Span
                | BuiltinOp::Drop,
            ) => (),
            _ => {
                return Err(invalid(
                    span,
                    match self.limit {
                        Limit::Via(_) => "via permits only pure calls and the named callback",
                        _ => "pure fn requires a pure contract for this call",
                    },
                ));
            }
        }
        Ok(())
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
            CallTarget::Builtin(op) if total_builtin(op, args) => (),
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
            match self.limit {
                Limit::Portable => self.portable_call(target, args, span)?,
                Limit::Pure | Limit::Via(_) => self.action_call(target, args, span)?,
            }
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
            C::If(condition, yes, no, _) => {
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
            C::Loop(_, head, body, _) => {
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
        } else if method.portable {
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

fn total_builtin(op: &BuiltinOp, args: &[CheckedArgument]) -> bool {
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
        Simd(SimdOp::ReduceSum) => floating(&args[0].value.ty),
        Simd(
            SimdOp::Load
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
