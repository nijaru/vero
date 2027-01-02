use super::const_expr::{binary, checked_value, failure, limit, unary};
use super::*;
use crate::diag::{Diagnostic, Result};

const STEPS: usize = 100_000;
const DEPTH: usize = 64;

type Value = Option<Constant>;
type Evaluation = std::result::Result<Value, Signal>;

enum Signal {
    Error(Diagnostic),
    Exit(Exit, Value),
}

impl From<Diagnostic> for Signal {
    fn from(value: Diagnostic) -> Self {
        Self::Error(value)
    }
}

struct Eval<'a> {
    program: &'a CheckedProgram,
    steps: usize,
    depth: usize,
    span: Span,
}

struct Frame<'a> {
    args: &'a [Type],
    locals: Vec<Value>,
}

impl CheckedProgram {
    pub(crate) fn const_span(&self) -> Span {
        self.functions.first().map_or(
            Span {
                file: FileId(0),
                start: 0,
                end: 0,
            },
            |f| f.span,
        )
    }

    /// Evaluate a checked scalar expression with the given generic substitution.
    pub fn eval_scalar(&self, expr: &CheckedExpr, args: &[Type]) -> Result<Constant> {
        self.eval_scalar_with_locals(expr, args, &std::collections::BTreeMap::new())
    }

    pub fn eval_scalar_with_locals(
        &self,
        expr: &CheckedExpr,
        args: &[Type],
        bindings: &std::collections::BTreeMap<LocalId, Constant>,
    ) -> Result<Constant> {
        let mut eval = Eval {
            program: self,
            steps: STEPS,
            depth: 0,
            span: expr.span,
        };
        let mut locals = vec![None; bindings.last_key_value().map_or(0, |(id, _)| id.0 + 1)];
        for (id, value) in bindings {
            locals[id.0] = Some(value.clone());
        }
        eval.expr(expr, &mut Frame { args, locals })
            .map_err(|signal| diagnostic(signal, expr.span))?
            .ok_or_else(|| failure(expr.span, "expected a scalar constant value"))
    }

    pub fn eval_const_type(&self, ty: &Type, span: Span) -> Result<Type> {
        let Type::Const(e) = ty else {
            return Ok(ty.clone());
        };
        let mut eval = Eval {
            program: self,
            steps: STEPS,
            depth: 0,
            span,
        };
        let value = eval
            .term(e, &[])
            .map_err(|signal| diagnostic(signal, span))?;
        Ok(ConstExpr::value(e.ty.clone(), value).expect("scalar type argument"))
    }

    /// Force concrete constants and report arithmetic and length errors at the
    /// call or specialization that supplied their arguments.
    pub fn validate_const_type(&self, ty: &Type, span: Span) -> Result<()> {
        if let Type::Const(e) = ty {
            if (e.literal().is_none() || matches!(e.ty, Type::Index(_))) && !ty.has_generic() {
                self.eval_const_type(ty, span)?;
            }
            return Ok(());
        }
        if let Type::Array { len, .. } = ty
            && !len.has_generic()
        {
            let len = self.eval_const_type(len, span)?;
            let n = len.as_const_integer();
            if !n.is_some_and(|n| (0..=isize::MAX as i128).contains(&n)) {
                return Err(failure(
                    span,
                    "array length must be a nonnegative integer constant within int range",
                ));
            }
        }
        if let Some((kind, args)) = self.gpu.descriptor(ty) {
            for dim in kind
                .dimensions(args)
                .iter()
                .filter(|dim| !dim.has_generic())
            {
                let value = self.eval_const_type(dim, span)?;
                super::check::gpu_decl::dimension(&value, span)?;
            }
        }
        let mut result = Ok(());
        ty.map_children(|child| {
            if result.is_ok() {
                result = self.validate_const_type(child, span);
            }
            child.clone()
        });
        result
    }
}

fn diagnostic(signal: Signal, span: Span) -> Diagnostic {
    match signal {
        Signal::Error(e) => e,
        Signal::Exit(..) => failure(span, "control transfer escaped constant evaluation"),
    }
}

fn scalar(value: Value, span: Span) -> std::result::Result<Constant, Signal> {
    value.ok_or_else(|| failure(span, "expected a scalar constant value").into())
}

fn integer(value: Constant, span: Span) -> std::result::Result<i128, Signal> {
    if let Constant::Integer(n) = value {
        Ok(n)
    } else {
        Err(failure(span, "expected an integer constant").into())
    }
}

fn boolean(value: Value, span: Span) -> std::result::Result<bool, Signal> {
    if let Some(Constant::Bool(b)) = value {
        Ok(b)
    } else {
        Err(failure(span, "expected a boolean constant").into())
    }
}

fn shorten(op: BinaryOp, a: &Constant) -> bool {
    matches!(
        (op, a),
        (BinaryOp::And, Constant::Bool(false)) | (BinaryOp::Or, Constant::Bool(true))
    )
}

fn convert(value: Constant, ty: &Type, span: Span) -> Result<Constant> {
    match (value, ty) {
        (Constant::Integer(n), Type::F32) => Ok(Constant::Float((n as f32) as f64)),
        (Constant::Integer(n), Type::F64) => Ok(Constant::Float(n as f64)),
        (Constant::Float(f), Type::F32) => Ok(Constant::Float((f as f32) as f64)),
        (Constant::Float(f), Type::F64) => Ok(Constant::Float(f)),
        (Constant::Integer(n), _) => checked_value(Constant::Integer(n), ty, span),
        _ => Err(failure(span, "constant conversion requires numeric types")),
    }
}

fn convert_exact(value: Constant, ty: &Type, span: Span) -> Result<Constant> {
    match (value, ty) {
        (Constant::Integer(n), Type::F32) => {
            let f = n as f32;
            if (f as i128) == n {
                Ok(Constant::Float(f as f64))
            } else {
                Err(failure(span, "constant conversion is not exact"))
            }
        }
        (Constant::Integer(n), Type::F64) => {
            let f = n as f64;
            if (f as i128) == n {
                Ok(Constant::Float(f))
            } else {
                Err(failure(span, "constant conversion is not exact"))
            }
        }
        (Constant::Float(f), Type::F32 | Type::F64) => {
            if f.is_finite() && (*ty == Type::F64 || (f as f32) as f64 == f) {
                Ok(Constant::Float(f))
            } else {
                Err(failure(span, "constant conversion is not exact"))
            }
        }
        (Constant::Float(f), _) if ty.integer_bounds().is_some() => {
            let (min, max) = ty.integer_bounds().unwrap();
            if f.is_finite() && f.trunc() == f && f >= (min as f64) && f < ((max + 1) as f64) {
                checked_value(Constant::Integer(f as i128), ty, span)
            } else {
                Err(failure(span, "constant conversion is not exact"))
            }
        }
        (Constant::Integer(n), _) => checked_value(Constant::Integer(n), ty, span),
        _ => Err(failure(span, "constant conversion requires numeric types")),
    }
}

pub(super) fn exact_trap_operand(e: &CheckedExpr) -> Option<&CheckedExpr> {
    let CheckedExprKind::Catch(value, handler) = &e.kind else {
        return None;
    };
    if !matches!(handler.pattern.kind, CheckedPatternKind::Wildcard)
        || handler.guard.is_some()
        || !matches!(
            handler.body.kind,
            CheckedExprKind::Call(CallTarget::Builtin(BuiltinOp::Trap), _)
        )
    {
        return None;
    }
    let CheckedExprKind::Call(CallTarget::Builtin(BuiltinOp::Simd(SimdOp::Exact)), args) =
        &value.kind
    else {
        return None;
    };
    if args.len() == 1 && !matches!(e.ty, Type::Simd(..)) {
        Some(&args[0].value)
    } else {
        None
    }
}

impl Eval<'_> {
    fn tick(&mut self, span: Span) -> Result<()> {
        self.steps = self
            .steps
            .checked_sub(1)
            .ok_or_else(|| limit(span, "constant evaluation exceeds 100000 steps"))?;
        Ok(())
    }

    fn call(
        &mut self,
        id: FnId,
        args: &[Type],
        values: Vec<(usize, Value)>,
        span: Span,
    ) -> Evaluation {
        if !self.program.const_functions.contains(&id) {
            return Err(failure(span, "constant evaluation requires a const fn call").into());
        }
        if self.program.pending_const_bodies.contains(&id) {
            return Err(failure(
                span,
                "cyclic constant dependency on a const fn being checked",
            )
            .into());
        }
        if self.depth >= DEPTH {
            return Err(limit(span, "constant evaluation call depth exceeds 64").into());
        }
        let f = &self.program.functions[id.0];
        if id == self.program.builtins.simd_preferred_width {
            let elem = args
                .first()
                .ok_or_else(|| failure(span, "preferred_width requires a lane type"))?;
            let (_, bytes) = representation::scalar(elem).ok_or_else(|| {
                failure(span, "preferred_width requires a concrete SimdLane type")
            })?;
            return Ok(Some(Constant::Integer((16 / bytes.size) as i128)));
        }
        let mut frame = Frame {
            args,
            locals: vec![None; f.locals.len()],
        };
        for (index, value) in values {
            frame.locals[f.params[index].local.0] = value;
        }
        self.depth += 1;
        let result = self.block(&f.body, &mut frame);
        self.depth -= 1;
        match result {
            Err(Signal::Exit(Exit::Return, value)) => Ok(value),
            other => other,
        }
    }

    fn term(&mut self, expr: &ConstExpr, args: &[Type]) -> std::result::Result<Constant, Signal> {
        self.tick(self.span)?;
        if let Some(value) = expr.literal() {
            if let Type::Index(bound) = &expr.ty {
                let Type::Const(bound) = bound.as_ref() else {
                    unreachable!("checked Index bound")
                };
                let limit = integer(self.term(bound, args)?, self.span)?;
                let index = integer(value.clone(), self.span)?;
                if !(0..limit).contains(&index) {
                    return Err(failure(self.span, "Index const argument is out of bounds").into());
                }
            }
            return Ok(value);
        }
        use ConstExprKind::*;
        let span = self.span;
        Ok(match &expr.kind {
            Param(i) => self.arg(*i, args, span)?,
            Unary(op, child) => unary(*op, self.term(child, args)?, &expr.ty, span)?,
            Binary(op, a, b) => {
                let left = self.term(a, args)?;
                if shorten(*op, &left) {
                    left
                } else {
                    binary(*op, left, self.term(b, args)?, &a.ty, span)?
                }
            }
            Convert(e) => convert(self.term(e, args)?, &expr.ty, span)?,
            Exact(e) => convert_exact(self.term(e, args)?, &expr.ty, span)?,
            If(c, a, b) => {
                let cond = boolean(Some(self.term(c, args)?), span)?;
                self.term(if cond { a } else { b }, args)?
            }
            Call(id, types, operands) => {
                let types = self.substitute_args(types, args)?;
                let mut values = Vec::with_capacity(operands.len());
                for (i, operand) in operands {
                    values.push((*i, Some(self.term(operand, args)?)));
                }
                scalar(self.call(*id, &types, values, span)?, span)?
            }
            _ => unreachable!(),
        })
    }

    fn arg(
        &mut self,
        index: usize,
        args: &[Type],
        span: Span,
    ) -> std::result::Result<Constant, Signal> {
        if let Some(Type::Const(e)) = args.get(index)
            && !args[index].has_generic()
        {
            self.term(e, &[])
        } else {
            Err(failure(span, "unresolved const argument").into())
        }
    }

    fn substitute_args(
        &mut self,
        types: &[Type],
        args: &[Type],
    ) -> std::result::Result<Vec<Type>, Signal> {
        types
            .iter()
            .map(|t| {
                let t = t.substitute(args);
                if let Type::Const(e) = &t {
                    let value = self.term(e, &[])?;
                    return Ok(ConstExpr::value(e.ty.clone(), value).expect("scalar type argument"));
                }
                Ok(t)
            })
            .collect()
    }

    fn block(&mut self, block: &CheckedBlock, frame: &mut Frame<'_>) -> Evaluation {
        self.tick(block.span)?;
        for stmt in &block.statements {
            self.tick(block.span)?;
            match stmt {
                CheckedStmt::Bind {
                    pattern,
                    value,
                    otherwise,
                } => {
                    let v = self.expr(value, frame)?;
                    if !bind(pattern, &v, frame)?
                        && let Some(otherwise) = otherwise
                    {
                        self.block(otherwise, frame)?;
                    }
                }
                CheckedStmt::Assign { place, op, value } if place.projections.is_empty() => {
                    let rhs = scalar(self.expr(value, frame)?, value.span)?;
                    let old = frame
                        .locals
                        .get_mut(place.root.0)
                        .ok_or_else(|| failure(place.span, "non-constant local"))?;
                    *old = Some(if let Some(op) = op {
                        binary(
                            *op,
                            scalar(old.clone(), place.span)?,
                            rhs,
                            &place.ty,
                            place.span,
                        )?
                    } else {
                        rhs
                    });
                }
                CheckedStmt::Expression(e) => {
                    self.expr(e, frame)?;
                }
                _ => {
                    return Err(
                        failure(block.span, "statement is not allowed in a const fn").into(),
                    );
                }
            }
        }
        match &block.tail {
            Some(tail) => self.expr(tail, frame),
            None => Ok(None),
        }
    }

    fn condition(
        &mut self,
        cond: &CheckedCondition,
        frame: &mut Frame<'_>,
    ) -> std::result::Result<bool, Signal> {
        match cond {
            CheckedCondition::Value(e) => boolean(self.expr(e, frame)?, e.span),
            CheckedCondition::Let(p, e) => bind(p, &self.expr(e, frame)?, frame),
            CheckedCondition::Comptime(ComptimePredicate::Scalar(e)) => {
                boolean(self.expr(e, frame)?, e.span)
            }
            CheckedCondition::Comptime(ComptimePredicate::Target(matches)) => Ok(*matches),
            CheckedCondition::Comptime(ComptimePredicate::Capability(ty, witness)) => {
                let env = GenericParams::default();
                let ty = ty.substitute_and_normalize(self.program, &env, frame.args);
                let witness = witness.substitute_and_normalize(self.program, &env, frame.args);
                Ok(ty.implements_trait(self.program, &env, &witness))
            }
        }
    }

    fn expr(&mut self, expr: &CheckedExpr, frame: &mut Frame<'_>) -> Evaluation {
        use CheckedExprKind as C;
        let span = expr.span;
        self.tick(span)?;
        let value = match &expr.kind {
            C::Literal(v) => Some(v.clone()),
            C::Const(id) => Some(self.program.consts[id.0].value.clone()),
            C::ConstParam(i) => Some(self.arg(*i, frame.args, span)?),
            C::ConstValue(e) => Some(self.term(e, frame.args)?),
            C::Place(place) if place.projections.is_empty() => frame
                .locals
                .get(place.root.0)
                .cloned()
                .ok_or_else(|| failure(span, "runtime local in constant expression"))?,
            C::Tuple(items) if items.is_empty() => None,
            C::Block(block) => return self.block(block, frame),
            C::Unary(op, a) => Some(unary(
                *op,
                scalar(self.expr(a, frame)?, span)?,
                &expr.ty.substitute(frame.args),
                span,
            )?),
            C::Binary(op, a, b) => {
                let left = scalar(self.expr(a, frame)?, span)?;
                if shorten(*op, &left) {
                    Some(left)
                } else {
                    Some(binary(
                        *op,
                        left,
                        scalar(self.expr(b, frame)?, span)?,
                        &a.ty.substitute(frame.args),
                        span,
                    )?)
                }
            }
            C::If(cond, yes, no) => {
                if self.condition(cond, frame)? {
                    return self.block(yes, frame);
                }
                return match no {
                    Some(no) => self.expr(no, frame),
                    None => Ok(None),
                };
            }
            C::Match(e, arms) => {
                let value = self.expr(e, frame)?;
                for arm in arms {
                    if bind(&arm.pattern, &value, frame)? {
                        if let Some(guard) = &arm.guard
                            && !boolean(self.expr(guard, frame)?, guard.span)?
                        {
                            continue;
                        }
                        return self.expr(&arm.body, frame);
                    }
                }
                return Err(failure(span, "no matching constant arm").into());
            }
            C::Loop(id, head, body) => return self.loop_body(*id, head, body, frame),
            C::Transfer { exit, value, .. } => {
                let value = match value {
                    Some(v) => self.expr(v, frame)?,
                    None => None,
                };
                return Err(Signal::Exit(*exit, value));
            }
            C::Call(CallTarget::Function(id, types), arguments) => {
                let types = self.substitute_args(types, frame.args)?;
                let mut values = Vec::with_capacity(arguments.len());
                for arg in arguments {
                    values.push((arg.parameter, self.expr(&arg.value, frame)?));
                }
                return self.call(*id, &types, values, span);
            }
            C::Call(CallTarget::Builtin(op), arguments) => {
                let mut values = arguments
                    .iter()
                    .map(|a| scalar(self.expr(&a.value, frame)?, a.value.span))
                    .collect::<std::result::Result<Vec<_>, _>>()?
                    .into_iter();
                match op {
                    BuiltinOp::Simd(SimdOp::ExactOrTrap) if !matches!(expr.ty, Type::Simd(..)) => {
                        Some(convert_exact(values.next().unwrap(), &expr.ty, span)?)
                    }
                    BuiltinOp::Simd(SimdOp::Widen | SimdOp::RoundTo)
                        if !matches!(expr.ty, Type::Simd(..)) =>
                    {
                        Some(convert(values.next().unwrap(), &expr.ty, span)?)
                    }
                    BuiltinOp::IndexWiden => {
                        Some(convert(values.next().unwrap(), &Type::Int, span)?)
                    }
                    BuiltinOp::Min | BuiltinOp::Max => {
                        let a = values.next().unwrap();
                        let b = values.next().unwrap();
                        let cmp = if matches!(op, BuiltinOp::Min) {
                            BinaryOp::Lt
                        } else {
                            BinaryOp::Gt
                        };
                        let select = binary(cmp, a.clone(), b.clone(), &expr.ty, span)?;
                        Some(if select == Constant::Bool(true) { a } else { b })
                    }
                    BuiltinOp::SimdPreferredWidth(width) => {
                        let w = match width {
                            Some(w) => *w,
                            None => {
                                let elem = frame.args.first().ok_or_else(|| {
                                    failure(span, "preferred_width requires a lane type")
                                })?;
                                let (_, bytes) = representation::scalar(elem).ok_or_else(|| {
                                    failure(
                                        span,
                                        "preferred_width requires a concrete SimdLane type",
                                    )
                                })?;
                                16 / bytes.size
                            }
                        };
                        Some(Constant::Integer(w as i128))
                    }
                    BuiltinOp::Assert => {
                        if values.next() != Some(Constant::Bool(true)) {
                            return Err(failure(span, "constant assertion failed").into());
                        }
                        None
                    }
                    _ => {
                        return Err(failure(
                            span,
                            "operation is not allowed in constant evaluation",
                        )
                        .into());
                    }
                }
            }
            C::Catch(..) if exact_trap_operand(expr).is_some() => {
                let operand = exact_trap_operand(expr).unwrap();
                let value = scalar(self.expr(operand, frame)?, operand.span)?;
                Some(convert_exact(value, &expr.ty, span)?)
            }
            _ => {
                return Err(failure(
                    span,
                    "expression is outside the scalar constant evaluation ceiling",
                )
                .into());
            }
        };
        Ok(value)
    }

    fn loop_body(
        &mut self,
        id: LoopId,
        head: &CheckedLoopHead,
        body: &CheckedBlock,
        frame: &mut Frame<'_>,
    ) -> Evaluation {
        let mut range =
            if let CheckedLoopHead::For(_, e) | CheckedLoopHead::ComptimeFor(_, e) = head {
                let CheckedExprKind::Range {
                    inclusive,
                    start: Some(start),
                    end,
                } = &e.kind
                else {
                    return Err(failure(
                        e.span,
                        "const fn for loops require a scalar range expression",
                    )
                    .into());
                };
                let start = integer(scalar(self.expr(start, frame)?, e.span)?, e.span)?;
                let end = end
                    .as_ref()
                    .map(|end| integer(scalar(self.expr(end, frame)?, e.span)?, e.span))
                    .transpose()?;
                Some((start, end, *inclusive))
            } else {
                None
            };
        loop {
            self.tick(body.span)?;
            match head {
                CheckedLoopHead::Loop => (),
                CheckedLoopHead::While(c) | CheckedLoopHead::Cursor(c)
                    if !self.condition(c, frame)? =>
                {
                    return Ok(None);
                }
                CheckedLoopHead::While(_) | CheckedLoopHead::Cursor(_) => (),
                CheckedLoopHead::Expanded(_) => {
                    unreachable!("constant evaluation precedes specialization")
                }
                CheckedLoopHead::For(pattern, _) | CheckedLoopHead::ComptimeFor(pattern, _) => {
                    let (n, end, inclusive) = range.as_mut().unwrap();
                    if end.is_some_and(|end| *n > end || (!*inclusive && *n == end)) {
                        return Ok(None);
                    }
                    checked_value(Constant::Integer(*n), &Type::Int, body.span)?;
                    bind(pattern, &Some(Constant::Integer(*n)), frame)?;
                    *n += 1;
                }
            }
            match self.block(body, frame) {
                Ok(_) => (),
                Err(Signal::Exit(Exit::Continue(target), _)) if id == target => (),
                Err(Signal::Exit(Exit::Break(target), value)) if id == target => return Ok(value),
                other => return other,
            }
        }
    }
}

fn bind(
    pattern: &CheckedPattern,
    value: &Value,
    frame: &mut Frame<'_>,
) -> std::result::Result<bool, Signal> {
    match &pattern.kind {
        CheckedPatternKind::Wildcard => Ok(true),
        CheckedPatternKind::Bind(id) => {
            if id.0 >= frame.locals.len() {
                frame.locals.resize(id.0 + 1, None);
            }
            frame.locals[id.0] = value.clone();
            Ok(true)
        }
        CheckedPatternKind::Literal(v) => Ok(value.as_ref() == Some(v)),
        CheckedPatternKind::IntegerRange(lo, hi) => {
            Ok(matches!(value, Some(Constant::Integer(n)) if (lo..=hi).contains(&n)))
        }
        _ => Err(failure(pattern.span, "non-scalar pattern in const fn").into()),
    }
}

/// Validate the entire checked body, not only the branch taken by an evaluation.
pub(super) fn validate_scalar_block(program: &CheckedProgram, block: &CheckedBlock) -> Result<()> {
    let expr = |e: &CheckedExpr| validate_scalar_expression(program, e);
    for stmt in &block.statements {
        match stmt {
            CheckedStmt::Bind {
                pattern,
                value,
                otherwise,
            } => {
                validate_pattern(pattern)?;
                expr(value)?;
                if let Some(otherwise) = otherwise {
                    validate_scalar_block(program, otherwise)?;
                }
            }
            CheckedStmt::Assign { place, value, .. } if place.projections.is_empty() => {
                expr(value)?
            }
            CheckedStmt::Expression(e) => expr(e)?,
            _ => {
                return Err(failure(
                    block.span,
                    "statement is not allowed in a const fn",
                ));
            }
        }
    }
    if let Some(tail) = &block.tail {
        expr(tail)?;
    }
    Ok(())
}

fn validate_pattern(pattern: &CheckedPattern) -> Result<()> {
    if matches!(
        pattern.kind,
        CheckedPatternKind::Wildcard
            | CheckedPatternKind::Bind(_)
            | CheckedPatternKind::Literal(_)
            | CheckedPatternKind::IntegerRange(..)
    ) {
        Ok(())
    } else {
        Err(failure(
            pattern.span,
            "only scalar patterns are allowed in a const fn",
        ))
    }
}

pub(super) fn validate_scalar_expression(program: &CheckedProgram, e: &CheckedExpr) -> Result<()> {
    use CheckedExprKind as C;
    let expr = |e: &CheckedExpr| validate_scalar_expression(program, e);
    let block = |b: &CheckedBlock| validate_scalar_block(program, b);
    let cond = |c: &CheckedCondition| match c {
        CheckedCondition::Value(e) => expr(e),
        CheckedCondition::Let(p, e) => {
            validate_pattern(p)?;
            expr(e)
        }
        CheckedCondition::Comptime(ComptimePredicate::Scalar(e)) => expr(e),
        CheckedCondition::Comptime(_) => Ok(()),
    };
    match &e.kind {
        C::Literal(_) | C::Const(_) | C::ConstParam(_) | C::ConstValue(_) => (),
        C::Place(p) if p.projections.is_empty() => (),
        C::Tuple(items) if items.is_empty() => (),
        C::Block(b) => block(b)?,
        C::Unary(_, e) => expr(e)?,
        C::Binary(_, a, b) => {
            expr(a)?;
            expr(b)?;
        }
        C::If(c, yes, no) => {
            cond(c)?;
            block(yes)?;
            if let Some(no) = no {
                expr(no)?;
            }
        }
        C::Match(e, arms) => {
            expr(e)?;
            for arm in arms {
                validate_pattern(&arm.pattern)?;
                if let Some(guard) = &arm.guard {
                    expr(guard)?;
                }
                expr(&arm.body)?;
            }
        }
        C::Loop(_, head, body) => {
            match &**head {
                CheckedLoopHead::Loop => (),
                CheckedLoopHead::While(c) | CheckedLoopHead::Cursor(c) => cond(c)?,
                CheckedLoopHead::For(p, range) | CheckedLoopHead::ComptimeFor(p, range) => {
                    validate_pattern(p)?;
                    let C::Range {
                        start: Some(start),
                        end,
                        ..
                    } = &range.kind
                    else {
                        return Err(failure(
                            range.span,
                            "const fn for loops require a scalar range expression",
                        ));
                    };
                    expr(start)?;
                    if let Some(end) = end {
                        expr(end)?;
                    }
                }
                CheckedLoopHead::Expanded(_) => {
                    unreachable!("constant validation precedes specialization")
                }
            }
            block(body)?;
        }
        C::Transfer {
            exit: Exit::Return | Exit::Break(_) | Exit::Continue(_),
            value,
            ..
        } => {
            if let Some(value) = value {
                expr(value)?;
            }
        }
        C::Catch(..) if exact_trap_operand(e).is_some() => {
            expr(exact_trap_operand(e).unwrap())?;
        }
        C::Call(target, arguments) => {
            match target {
                CallTarget::Function(id, _) if program.const_functions.contains(id) => (),
                CallTarget::Builtin(
                    BuiltinOp::Simd(SimdOp::Widen | SimdOp::RoundTo | SimdOp::ExactOrTrap)
                    | BuiltinOp::SimdPreferredWidth(_)
                    | BuiltinOp::IndexWiden
                    | BuiltinOp::Min
                    | BuiltinOp::Max
                    | BuiltinOp::Assert,
                ) if !matches!(e.ty, Type::Simd(..)) => (),
                _ => {
                    return Err(failure(
                        e.span,
                        "call is outside the scalar constant evaluation ceiling",
                    ));
                }
            }
            for argument in arguments {
                expr(&argument.value)?;
            }
        }
        _ => {
            return Err(failure(
                e.span,
                "expression is outside the scalar constant evaluation ceiling",
            ));
        }
    }
    Ok(())
}
