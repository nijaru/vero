//! Operational ceiling for the hosted CPU compute foundation. A portable
//! declaration is verified against the checked operations and call graph;
//! accepting its header alone would allow hidden host effects.

use super::*;

use crate::checked::types::{enum_payload_types, find_matching_impl};

pub(super) fn check(program: &CheckedProgram, callbacks: &[compute::Callback]) -> Result<()> {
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
pub(super) fn callback(
    program: &CheckedProgram,
    env: &GenericParams,
    expr: &CheckedExpr,
) -> Result<(FnId, BTreeSet<FnId>)> {
    let function = callable(program, expr)?;
    let mut ceiling = Ceiling {
        program,
        env,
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

struct Ceiling<'a> {
    program: &'a CheckedProgram,
    env: &'a GenericParams,
    calls: BTreeSet<FnId>,
}

impl Ceiling<'_> {
    fn storage(&self, ty: &Type, span: Span) -> Result<()> {
        let ty = ty.normalize(self.program, self.env);
        match &ty {
            Type::Never | Type::Mask(_) => Ok(()),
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
            Type::Closure(shape) => captures(self.program, self.env, shape),
            _ if transfer::facts(self.program, self.env, &ty).transfer => Ok(()),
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
                if !ownership::may_have_custom_drop(self.program, self.env, &ty) =>
            {
                enum_payload_types(&self.program.enums[id.0], args)
                    .iter()
                    .try_for_each(|ty| self.storage(ty, span))
            }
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

    fn expr(&mut self, expr: &CheckedExpr) -> Result<()> {
        use CheckedExprKind as C;
        let span = expr.span;
        if self.program.unsafe_blocks.contains(&expr.id) {
            return Err(outside(span, "unsafe blocks are not portable"));
        }
        self.storage(&expr.ty, span)?;
        match &expr.kind {
            C::Literal(_) | C::Const(_) | C::ConstParam(_) | C::ConstValue(_) => Ok(()),
            C::Place(place) => self.place(place),
            C::Closure(captures) => captures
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
                if *op == UnaryOp::Negate && !floating(&value.ty) {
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
            C::Propagate { value, .. } => self.expr(value),
            C::Catch(value, arm) => {
                self.expr(value)?;
                self.arm(arm)
            }
            C::Coalesce(left, right) | C::ReportOrReturn(left, right) => {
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
            C::Call(target, args) => {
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
                        if !matches!(callee.kind, C::FunctionAddress(..)) {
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
                args.iter().try_for_each(|arg| self.expr(&arg.value))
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
                .or(method.default_function())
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
            Projection::Index(index) if self.program.proven_indexes.contains(&index.id) => {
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
        use BinaryOp::*;
        match op {
            Eq | Ne | Lt | Le | Gt | Ge | BitAnd | BitOr | BitXor | And | Or => Ok(()),
            Add | Sub | Mul | Div if floating(operand) => Ok(()),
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
        IndexTryFrom
        | IndexWiden
        | Min
        | Max
        | Integer(_)
        | RoundFrom { .. }
        | FloatTryFrom { .. }
        | FloatToIntExact { .. }
        | ToBits
        | FromBits
        | MulAdd
        | TruncFromFloat { fallible: true, .. }
        | Convert { fallible: true, .. }
        | Len
        | IsEmpty
        | Span
        | SpanMut
        | Drop
        | Get
        | SpanInspect => true,
        Simd(SimdOp::ReduceSum) => floating(&args[0].value.ty),
        Simd(SimdOp::MaskedLoad | SimdOp::MaskedStore) => false,
        Simd(_) => true,
        _ => false,
    }
}

fn outside(span: Span, message: &str) -> Diagnostic {
    invalid(span, format!("{message} in portable fn"))
}
