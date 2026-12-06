//! Operational ceiling for the hosted CPU compute foundation. A portable
//! declaration is verified against the checked operations and call graph;
//! accepting its header alone would allow hidden host effects.

use super::*;

pub(super) fn check(program: &CheckedProgram) -> Result<()> {
    let portable = &program.portable_functions;
    let mut remaining = BTreeMap::new();
    let mut callers: BTreeMap<FnId, Vec<FnId>> = BTreeMap::new();
    let mut ready = Vec::new();
    for &id in portable {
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
            _ if transfer::facts(self.program, self.env, &ty).transfer => Ok(()),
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
        self.storage(&expr.ty, span)?;
        match &expr.kind {
            C::Literal(_) | C::Const(_) | C::ConstParam(_) | C::ConstValue(_) => Ok(()),
            C::Place(place) => self.place(place),
            C::Block(block) => self.block(block),
            C::Tuple(items) | C::Array(items) => items.iter().try_for_each(|item| self.expr(item)),
            C::Repeat(item, _) => self.expr(item),
            C::Record(_, fields) | C::Variant(_, fields) => {
                fields.iter().try_for_each(|(_, item)| self.expr(item))
            }
            C::Project(value, projection) => {
                self.expr(value)?;
                self.projection(projection)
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
            .try_for_each(|projection| self.projection(projection))
    }

    fn projection(&mut self, projection: &Projection) -> Result<()> {
        match projection {
            Projection::Field(_) => Ok(()),
            Projection::Index(index) if self.program.proven_indexes.contains(&index.id) => {
                self.expr(index)
            }
            Projection::Index(index) => Err(outside(
                index.span,
                "portable indexing needs a checked bound",
            )),
            _ => unreachable!("type checking excludes hosted projection storage"),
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
        | WrappingAdd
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
        | Get => true,
        Simd(SimdOp::ReduceSum) => floating(&args[0].value.ty),
        Simd(SimdOp::MaskedLoad | SimdOp::MaskedStore) => false,
        Simd(_) => true,
        _ => false,
    }
}

fn outside(span: Span, message: &str) -> Diagnostic {
    invalid(span, format!("{message} in portable fn"))
}
