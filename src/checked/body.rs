use super::*;
use CheckedExprKind as C;
use CheckedPatternKind as Pat;
use ast::{Condition, ExprKind as E, LoopHead, PatternKind as P, StmtKind};

pub(super) fn check(
    checker: &mut Checker<'_>,
    params: &[CheckedParam],
    from: &[usize],
    ret: Type,
    err: Option<Type>,
    source: &ast::Block,
) -> Result<(Vec<CheckedLocal>, CheckedBlock)> {
    let mut body = Body {
        checker,
        ret: ret.clone(),
        err,
        locals: Vec::new(),
        scopes: vec![BTreeMap::new()],
        loops: Vec::new(),
        next_loop: 0,
        next_defer: 0,
        in_defer: false,
        guard_bindings: BTreeSet::new(),
    };
    for p in params {
        body.local(&p.name, p.ty.clone(), p.intent != ParamIntent::Read, p.span);
    }
    let mut block = body.block(source, Some(&ret), true)?;
    let exit = if body.err.is_some() {
        Exit::ReturnOk
    } else {
        Exit::Return
    };
    ownership::check(
        &mut body.checker.checked,
        params,
        &body.locals,
        from,
        &mut block,
        exit,
    )?;
    Ok((body.locals, block))
}

struct LoopContext {
    id: LoopId,
    label: Option<String>,
    breaks: bool,
    result: Option<Type>,
}

struct Body<'a, 'h> {
    checker: &'a mut Checker<'h>,
    ret: Type,
    err: Option<Type>,
    locals: Vec<CheckedLocal>,
    scopes: Vec<BTreeMap<String, LocalId>>,
    loops: Vec<LoopContext>,
    next_loop: usize,
    next_defer: usize,
    in_defer: bool,
    guard_bindings: BTreeSet<LocalId>,
}

impl Body<'_, '_> {
    fn program(&self) -> &CheckedProgram {
        &self.checker.checked
    }

    fn local(&mut self, name: &str, ty: Type, mutable: bool, span: Span) -> LocalId {
        let id = LocalId(self.locals.len());
        self.locals.push(CheckedLocal {
            name: name.into(),
            ty,
            mutable,
            borrowed: false,
            span,
        });
        self.scopes.last_mut().unwrap().insert(name.into(), id);
        id
    }

    fn find_local(&self, name: &str) -> Option<LocalId> {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(name).copied())
    }

    fn lookup(&self, expr: &ast::Expr) -> Result<Option<Binding>> {
        let parts = path(expr);
        if parts
            .first()
            .is_some_and(|name| self.find_local(name).is_some())
        {
            return Ok(None);
        }
        self.checker.lookup(expr.span, parts.into_iter())
    }

    fn node(&mut self, span: Span, ty: Type, kind: C) -> CheckedExpr {
        let id = ExprId(self.checker.next_expr);
        self.checker.next_expr += 1;
        CheckedExpr {
            id,
            span,
            ty,
            kind,
            acquisition: None,
            origins: OriginSet::new(),
            loans: Vec::new(),
        }
    }

    fn own(&self, mut expr: CheckedExpr) -> Result<CheckedExpr> {
        if expr.place().is_some() && expr.acquisition.is_none() {
            expr.acquisition = Some(if expr.ty.is_copy(self.program()) {
                Acquisition::Copy
            } else {
                Acquisition::Move
            });
        } else if !expr.ty.is_copy(self.program()) && projects_through_span(&expr) {
            return Err(Diagnostic::invalid(
                "V1002",
                "cannot move non-Copy element out of an indexed span",
            )
            .at(expr.span));
        }
        if expr.acquisition == Some(Acquisition::Move)
            && let Some(place) = expr.place()
            && self.guard_bindings.contains(&place.root)
        {
            return Err(Diagnostic::invalid(
                "V1002",
                "a match guard may only read its pattern bindings",
            )
            .at(expr.span));
        }
        Ok(expr)
    }

    fn writable_expr(&self, expr: &CheckedExpr) -> Result<()> {
        match &expr.kind {
            C::Place(place) => self.writable(place),
            C::Project(base, Projection::Index(_)) => {
                if matches!(base.ty, Type::MutSpan(_)) {
                    Ok(())
                } else {
                    Err(Diagnostic::invalid(
                        "V1003",
                        "cannot mutate through a read-only span or temporary",
                    )
                    .at(expr.span))
                }
            }
            C::Project(base, Projection::Field(_)) => self.writable_expr(base),
            _ => Err(
                Diagnostic::invalid("V1003", "mutable access requires a writable place")
                    .at(expr.span),
            ),
        }
    }

    fn value(&mut self, expr: &ast::Expr, expected: Option<&Type>) -> Result<CheckedExpr> {
        let expr = self.expr(expr, expected)?;
        self.own(expr)
    }

    fn pattern_value(
        &mut self,
        expr: &ast::Expr,
        expected: Option<&Type>,
        destructure: bool,
    ) -> Result<CheckedExpr> {
        let mut value = self.expr(expr, expected)?;
        if destructure
            && value.place().is_some()
            && value.acquisition.is_none()
            && !value.ty.is_copy(self.program())
        {
            value.acquisition = Some(Acquisition::MatchRead);
            Ok(value)
        } else {
            self.own(value)
        }
    }

    fn sum_value(&mut self, source: &ast::Expr, expected: Option<&Type>) -> Result<CheckedExpr> {
        let value = self.expr(source, expected)?;
        if value.place().is_some()
            && value.acquisition.is_none()
            && !value.ty.is_copy(self.program())
        {
            return Err(Diagnostic::invalid(
                "V1002",
                "extracting an affine payload from a named wrapper requires take",
            )
            .at(value.span));
        }
        self.own(value)
    }

    fn pattern_for_value(
        &mut self,
        pattern: &ast::Pattern,
        ty: &Type,
        value: &CheckedExpr,
        mutable: bool,
    ) -> Result<CheckedPattern> {
        let start = self.locals.len();
        let pattern = self.pattern(pattern, ty, mutable)?;
        if value.acquisition == Some(Acquisition::MatchRead) {
            for index in start..self.locals.len() {
                let borrowed = !self.locals[index].ty.is_copy(self.program());
                self.locals[index].borrowed = borrowed;
                self.locals[index].mutable &= !borrowed;
            }
        }
        Ok(pattern)
    }

    fn block(
        &mut self,
        source: &ast::Block,
        expected: Option<&Type>,
        owning_tail: bool,
    ) -> Result<CheckedBlock> {
        self.scopes.push(BTreeMap::new());
        let mut block = empty_block(source.span);
        for stmt in &source.statements {
            let checked = match &stmt.kind {
                StmtKind::Binding {
                    mutable,
                    pattern,
                    ty,
                    value,
                    otherwise,
                } => {
                    let ty = ty.as_ref().map(|ty| self.checker.ty(ty)).transpose()?;
                    let destructure = !matches!(&pattern.kind, P::Path { contextual: false, names } if names.len() == 1 && names[0] != "None");
                    let value = self.pattern_value(value, ty.as_ref(), destructure)?;
                    let otherwise = otherwise
                        .as_ref()
                        .map(|b| self.block(b, None, true))
                        .transpose()?;
                    if let Some(otherwise) = &otherwise
                        && otherwise.ty != Type::Never
                    {
                        return Err(invalid(otherwise.span, "let else block must diverge"));
                    }
                    let pattern = self.pattern_for_value(
                        pattern,
                        ty.as_ref().unwrap_or(&value.ty),
                        &value,
                        *mutable,
                    )?;
                    if otherwise.is_none() && !self.irrefutable(&pattern) {
                        return Err(invalid(pattern.span, "refutable binding requires let else"));
                    }
                    if value.ty == Type::Never {
                        block.ty = Type::Never;
                    }
                    CheckedStmt::Bind {
                        pattern,
                        value,
                        otherwise,
                    }
                }
                StmtKind::Assign { op, place, value } => {
                    let mut destination = self.expr(place, None)?;
                    let C::Place(place) =
                        std::mem::replace(&mut destination.kind, C::Tuple(Vec::new()))
                    else {
                        return Err(invalid(place.span, "assignment requires a place"));
                    };
                    self.writable(&place)?;
                    let value = self.value(value, Some(&place.ty))?;
                    let op = (*op != "=")
                        .then(|| binary_op(op.trim_end_matches('='), stmt.span))
                        .transpose()?;
                    if let Some(op) = op {
                        self.binary_types(op, &place.ty, &value.ty, stmt.span)?;
                    }
                    if value.ty == Type::Never {
                        block.ty = Type::Never;
                    }
                    CheckedStmt::Assign { place, op, value }
                }
                StmtKind::Expression(expr) => {
                    let expr = self.value(expr, None)?;
                    if expr.ty == Type::Never {
                        block.ty = Type::Never;
                    }
                    CheckedStmt::Expression(expr)
                }
                StmtKind::Defer(expr) => {
                    let was_deferred = std::mem::replace(&mut self.in_defer, true);
                    let expr = self.expr(expr, Some(&Type::Void))?;
                    self.in_defer = was_deferred;
                    let id = DeferId(self.next_defer);
                    self.next_defer += 1;
                    CheckedStmt::Defer(id, expr)
                }
                _ => return Err(unsupported(stmt.span, "statement")),
            };
            block.statements.push(checked);
        }
        if let Some(tail) = &source.tail {
            let expr = self.expr(
                tail,
                if block.ty == Type::Never {
                    None
                } else {
                    expected
                },
            )?;
            if block.ty != Type::Never {
                block.ty = expr.ty.clone();
            }
            block.tail = Some(Box::new(if owning_tail { self.own(expr)? } else { expr }));
        }
        self.scopes.pop();
        expect(self.program(), source.span, &block.ty, expected)?;
        Ok(block)
    }

    fn expr(&mut self, expr: &ast::Expr, expected: Option<&Type>) -> Result<CheckedExpr> {
        let span = expr.span;
        let (ty, kind) = match &expr.kind {
            E::Literal(lit) => {
                let (ty, constant) = literal(lit, expected, false, span)?;
                (ty, C::Literal(constant))
            }
            E::Group(inner) => {
                let mut resolved = self.expr(inner, expected)?;
                resolved.span = span;
                return Ok(resolved);
            }
            E::Name(name) if self.find_local(name).is_some() => {
                let root = self.find_local(name).unwrap();
                let ty = self.locals[root.0].ty.clone();
                (
                    ty.clone(),
                    C::Place(CheckedPlace {
                        root,
                        projections: Vec::new(),
                        ty,
                        span,
                    }),
                )
            }
            E::Name(_) | E::Case(_) => return self.named(expr, expected),
            E::Field(base, field) => {
                match self.lookup(expr)? {
                    Some(Binding::Declaration(id))
                        if matches!(self.checker.declarations[&id], Declaration::Const(_)) =>
                    {
                        return self.named(expr, expected);
                    }
                    _ => {}
                }
                if let Some(Type::Enum(_)) = self.nominal_expr(base)? {
                    return self.construct_variant(expr, Vec::new(), expected);
                }
                let base = self.expr(base, None)?;
                let (field, ty) = self.field(&base.ty, field, span)?;
                return self.project(base, Projection::Field(field), ty, span, expected);
            }
            E::Index(base, args) => {
                let base = self.expr(base, None)?;
                let [arg] = args.as_slice() else {
                    return Err(invalid(span, "indexing requires one index"));
                };
                let ty = base
                    .ty
                    .element()
                    .cloned()
                    .ok_or_else(|| invalid(span, "type does not support indexing"))?;
                let index = self.expr(arg, Some(&Type::Int))?;
                return self.project(base, Projection::Index(Box::new(index)), ty, span, expected);
            }
            E::Tuple(items) => {
                let hints = match expected {
                    Some(Type::Tuple(hints)) if hints.len() == items.len() => Some(hints),
                    _ => None,
                };
                let items = items
                    .iter()
                    .enumerate()
                    .map(|(i, item)| self.value(item, hints.map(|hints| &hints[i])))
                    .collect::<Result<Vec<_>>>()?;
                (
                    Type::Tuple(items.iter().map(|item| item.ty.clone()).collect()),
                    C::Tuple(items),
                )
            }
            E::Array(items) => {
                let element = self.array_hint(expected, items.len() as u64, span)?;
                let elem = match element {
                    Some(elem) => elem.clone(),
                    None => {
                        let hint = items
                            .iter()
                            .find(|item| !untyped_number(item))
                            .or_else(|| items.first())
                            .ok_or_else(|| {
                                invalid(span, "empty array requires a contextual element type")
                            })?;
                        // Keep the checked inference operand for reuse below.
                        let probe = self.value(hint, None)?;
                        let elem = probe.ty.clone();
                        let mut saved = Some(probe);
                        let items = items
                            .iter()
                            .map(|item| {
                                if std::ptr::eq(item, hint) {
                                    Ok(saved.take().unwrap())
                                } else {
                                    self.value(item, Some(&elem))
                                }
                            })
                            .collect::<Result<Vec<_>>>()?;
                        return Ok(self.node(
                            span,
                            Type::Array {
                                elem: Box::new(elem),
                                len: items.len() as u64,
                            },
                            C::Array(items),
                        ));
                    }
                };
                let items = items
                    .iter()
                    .map(|item| self.value(item, Some(&elem)))
                    .collect::<Result<Vec<_>>>()?;
                (
                    Type::Array {
                        elem: Box::new(elem),
                        len: items.len() as u64,
                    },
                    C::Array(items),
                )
            }
            E::Repeat(value, len) => {
                let len = self.checker.length(len)?;
                let value = self.value(value, self.array_hint(expected, len, span)?)?;
                if len > 1 && !value.ty.is_copy(self.program()) {
                    return Err(invalid(value.span, "repetition requires a Copy element"));
                }
                (
                    Type::Array {
                        elem: Box::new(value.ty.clone()),
                        len,
                    },
                    C::Repeat(Box::new(value), len),
                )
            }
            E::Record {
                constructor,
                fields,
            } => return self.record(constructor, fields, expected, span),
            E::Call(callee, args) => return self.call(callee, args, expected, span),
            E::Unary("-", inner)
                if matches!(
                    inner.kind,
                    E::Literal(Literal::Integer { .. } | Literal::Float { .. })
                ) =>
            {
                let E::Literal(lit) = &inner.kind else {
                    unreachable!()
                };
                let (ty, constant) = literal(lit, expected, true, span)?;
                (ty, C::Literal(constant))
            }
            E::Unary("take", inner) => {
                let e = self.expr(inner, expected)?;
                let mut e = self.own(e)?;
                e.span = span;
                return Ok(e);
            }
            E::Unary(op, inner) => {
                let inner = self.expr(inner, expected)?;
                let unary = match *op {
                    "-" if is_number(&inner.ty)
                        && inner.ty.integer_bounds().is_none_or(|(lo, _)| lo < 0) =>
                    {
                        UnaryOp::Negate
                    }
                    "~" if inner.ty.integer_bounds().is_some() => UnaryOp::BitNot,
                    "not" if inner.ty == Type::Bool => UnaryOp::Not,
                    _ => return Err(invalid(span, format!("invalid operand for {op}"))),
                };
                (inner.ty.clone(), C::Unary(unary, Box::new(inner)))
            }
            E::Binary("??", left, right) => {
                let hint = expected.cloned().map(|ty| Type::Option(Box::new(ty)));
                let left = self.sum_value(left, hint.as_ref())?;
                let Type::Option(elem) = &left.ty else {
                    return Err(invalid(left.span, "?? requires Option"));
                };
                let right = self.value(right, Some(elem))?;
                (*elem.clone(), C::Coalesce(Box::new(left), Box::new(right)))
            }
            E::Binary(op, left, right) => {
                let op = binary_op(op, span)?;
                let hint = if matches!(op, BinaryOp::And | BinaryOp::Or) {
                    Some(&Type::Bool)
                } else {
                    expected.filter(|_| !comparison(op))
                };
                let (left, right) =
                    if hint.is_none() && untyped_number(left) && !untyped_number(right) {
                        let right = self.expr(right, None)?;
                        (self.expr(left, Some(&right.ty))?, right)
                    } else {
                        let left = self.expr(left, hint)?;
                        let right = self.expr(right, Some(&left.ty))?;
                        (left, right)
                    };
                let ty = self.binary_types(op, &left.ty, &right.ty, span)?;
                (ty, C::Binary(op, Box::new(left), Box::new(right)))
            }
            E::Range {
                inclusive,
                start,
                end,
            } => {
                let start = start
                    .as_ref()
                    .map(|expr| self.expr(expr, Some(&Type::Int)))
                    .transpose()?
                    .map(Box::new);
                let end = end
                    .as_ref()
                    .map(|expr| self.expr(expr, Some(&Type::Int)))
                    .transpose()?
                    .map(Box::new);
                (
                    Type::Range(Box::new(Type::Int)),
                    C::Range {
                        inclusive: *inclusive,
                        start,
                        end,
                    },
                )
            }
            E::Propagate(inner) => {
                self.ensure_transfer(span)?;
                let value = self.sum_value(inner, None)?;
                let (ty, failure) = match &value.ty {
                    Type::Result { ok, err } if **err == Type::Never => (*ok.clone(), None),
                    Type::Result { ok, err } if self.err.as_ref() == Some(err) => {
                        (*ok.clone(), Some(Exit::Fail))
                    }
                    Type::Result { ok, err }
                        if self.err.is_none()
                            && matches!(&self.ret, Type::Result { err: target, .. } if target == err) =>
                    {
                        (*ok.clone(), Some(Exit::ReturnErr))
                    }
                    Type::Option(elem)
                        if self.err.is_none() && matches!(self.ret, Type::Option(_)) =>
                    {
                        (*elem.clone(), Some(Exit::ReturnNone))
                    }
                    _ => {
                        return Err(invalid(
                            span,
                            "? requires an enclosing compatible Result or Option return",
                        ));
                    }
                };
                (
                    ty,
                    C::Propagate {
                        value: Box::new(value),
                        failure,
                        cleanup: Vec::new(),
                    },
                )
            }
            E::Catch { value, handler } => {
                let value = self.pattern_value(value, None, true)?;
                let Type::Result { ok, err } = &value.ty else {
                    return Err(invalid(value.span, "catch requires Result"));
                };
                if value.acquisition == Some(Acquisition::MatchRead) && !ok.is_copy(self.program())
                {
                    return Err(Diagnostic::invalid(
                        "V1002",
                        "extracting an affine success payload from a named Result requires take",
                    )
                    .at(value.span));
                }
                let handler = self.arm(handler, err, Some(ok), Some(&value))?;
                if !self.irrefutable(&handler.pattern) {
                    return Err(invalid(
                        handler.pattern.span,
                        "catch pattern must cover every error",
                    ));
                }
                (*ok.clone(), C::Catch(Box::new(value), Box::new(handler)))
            }
            E::Block(b) => {
                let b = self.block(b, expected, true)?;
                (b.ty.clone(), C::Block(b))
            }
            E::If {
                condition,
                body,
                otherwise,
            } => {
                self.scopes.push(BTreeMap::new());
                let condition = self.condition(condition)?;
                let body = self.block(
                    body,
                    if otherwise.is_some() {
                        expected
                    } else {
                        Some(&Type::Void)
                    },
                    true,
                )?;
                self.scopes.pop();
                let fallback = expected.or_else(|| (body.ty != Type::Never).then_some(&body.ty));
                let otherwise = otherwise
                    .as_ref()
                    .map(|expr| self.value(expr, fallback))
                    .transpose()?
                    .map(Box::new);
                let ty = self.join(
                    &body.ty,
                    otherwise.as_ref().map_or(&Type::Void, |e| &e.ty),
                    span,
                )?;
                (ty, C::If(Box::new(condition), body, otherwise, Vec::new()))
            }
            E::Match { scrutinee, arms } => {
                let scrutinee = self.pattern_value(scrutinee, None, true)?;
                let mut ty = Type::Never;
                let mut checked = Vec::new();
                for arm in arms {
                    let arm = self.arm(
                        arm,
                        &scrutinee.ty,
                        expected.or_else(|| (ty != Type::Never).then_some(&ty)),
                        Some(&scrutinee),
                    )?;
                    ty = self.join(&ty, &arm.body.ty, arm.body.span)?;
                    checked.push(arm);
                }
                self.exhaustive(&scrutinee.ty, &checked, span)?;
                (ty, C::Match(Box::new(scrutinee), checked))
            }
            E::Loop { label, head, body } => {
                let id = LoopId(self.next_loop);
                self.next_loop += 1;
                let range = if let LoopHead::For(_, range) = head.as_ref() {
                    Some(self.expr(range, Some(&Type::Range(Box::new(Type::Int))))?)
                } else {
                    None
                };
                let result = match head.as_ref() {
                    LoopHead::Loop => expected.cloned(),
                    _ => Some(Type::Void),
                };
                self.loops.push(LoopContext {
                    id,
                    label: label.clone(),
                    breaks: false,
                    result,
                });
                self.scopes.push(BTreeMap::new());
                let head = match head.as_ref() {
                    LoopHead::Loop => CheckedLoopHead::Loop,
                    LoopHead::While(condition) => {
                        CheckedLoopHead::While(self.condition(condition)?)
                    }
                    LoopHead::For(pattern, _) => {
                        let range = range.unwrap();
                        let Type::Range(elem) = &range.ty else {
                            return Err(invalid(range.span, "for requires an integer range"));
                        };
                        if matches!(range.kind, C::Range { start: None, .. }) {
                            return Err(invalid(range.span, "for range requires a start"));
                        }
                        let pattern = self.pattern(pattern, elem, false)?;
                        if !self.irrefutable(&pattern) {
                            return Err(invalid(pattern.span, "for pattern must be irrefutable"));
                        }
                        CheckedLoopHead::For(pattern, range)
                    }
                };
                let body = self.block(body, Some(&Type::Void), true)?;
                self.scopes.pop();
                let context = self.loops.pop().unwrap();
                let ty = if matches!(head, CheckedLoopHead::Loop) && !context.breaks {
                    Type::Never
                } else {
                    context.result.unwrap_or(Type::Void)
                };
                (ty, C::Loop(id, Box::new(head), body, Vec::new()))
            }
            E::Transfer { kind, label, value } => {
                return self.transfer(kind, label.as_deref(), value.as_deref(), span);
            }
            _ => return Err(unsupported(span, "expression")),
        };
        expect(self.program(), span, &ty, expected)?;
        Ok(self.node(span, ty, kind))
    }

    fn array_hint<'t>(
        &self,
        expected: Option<&'t Type>,
        len: u64,
        span: Span,
    ) -> Result<Option<&'t Type>> {
        match expected {
            Some(Type::Array { len: want, .. }) if *want != len => Err(invalid(
                span,
                format!("expected {want} array elements, found {len}"),
            )),
            Some(Type::Array { elem, .. }) => Ok(Some(elem)),
            _ => Ok(None),
        }
    }

    fn join(&self, left: &Type, right: &Type, span: Span) -> Result<Type> {
        if *left == Type::Never {
            return Ok(right.clone());
        }
        expect(self.program(), span, right, Some(left))?;
        Ok(left.clone())
    }

    fn binary_types(&self, op: BinaryOp, left: &Type, right: &Type, span: Span) -> Result<Type> {
        use BinaryOp::*;
        expect(self.program(), span, right, Some(left))?;
        if *left == Type::Never || *right == Type::Never {
            return Ok(if matches!(op, And | Or) && *left != Type::Never {
                Type::Bool
            } else {
                Type::Never
            });
        }
        let valid = match op {
            Eq | Ne | Lt | Le | Gt | Ge => {
                is_number(left) || matches!(left, Type::Bool | Type::Str)
            }
            Add | Sub | Mul | Div => is_number(left),
            Rem | Shl | Shr | BitAnd | BitOr | BitXor => left.integer_bounds().is_some(),
            And | Or => *left == Type::Bool,
        };
        if !valid {
            return Err(invalid(
                span,
                "operator is not available for this operand type",
            ));
        }
        Ok(if comparison(op) {
            Type::Bool
        } else {
            left.clone()
        })
    }

    fn ensure_transfer(&self, span: Span) -> Result<()> {
        if self.in_defer {
            return Err(invalid(span, "defer cannot transfer control"));
        }
        Ok(())
    }

    fn transfer(
        &mut self,
        kind: &str,
        label: Option<&str>,
        value: Option<&ast::Expr>,
        span: Span,
    ) -> Result<CheckedExpr> {
        self.ensure_transfer(span)?;
        if matches!(kind, "break" | "continue") {
            let index = self
                .loops
                .iter()
                .rposition(|context| label.is_none() || context.label.as_deref() == label)
                .ok_or_else(|| invalid(span, "loop transfer has no matching loop"))?;
            let id = self.loops[index].id;
            if kind == "continue" {
                return Ok(self.node(
                    span,
                    Type::Never,
                    C::Transfer {
                        exit: Exit::Continue(id),
                        value: None,
                        cleanup: Vec::new(),
                    },
                ));
            }
            let hint = self.loops[index].result.clone();
            let value = value
                .map(|value| self.value(value, hint.as_ref()))
                .transpose()?
                .map(Box::new);
            let ty = value.as_ref().map_or(&Type::Void, |value| &value.ty);
            expect(self.program(), span, ty, hint.as_ref())?;
            if *ty != Type::Never {
                self.loops[index].breaks = true;
                self.loops[index].result = Some(ty.clone());
            }
            return Ok(self.node(
                span,
                Type::Never,
                C::Transfer {
                    exit: Exit::Break(id),
                    value,
                    cleanup: Vec::new(),
                },
            ));
        }
        let (exit, ty) = match kind {
            "return" => (
                if self.err.is_some() {
                    Exit::ReturnOk
                } else {
                    Exit::Return
                },
                self.ret.clone(),
            ),
            "fail" => (
                Exit::Fail,
                self.err
                    .clone()
                    .ok_or_else(|| invalid(span, "fail requires a written fallible header"))?,
            ),
            _ => unreachable!(),
        };
        if value.is_none() && ty != Type::Void {
            return Err(invalid(span, "transfer requires a value"));
        }
        let value = value
            .map(|value| self.value(value, Some(&ty)))
            .transpose()?
            .map(Box::new);
        Ok(self.node(
            span,
            Type::Never,
            C::Transfer {
                exit,
                value,
                cleanup: Vec::new(),
            },
        ))
    }

    fn condition(&mut self, condition: &ast::Condition) -> Result<CheckedCondition> {
        Ok(match condition {
            Condition::Value(expr) => CheckedCondition::Value(self.expr(expr, Some(&Type::Bool))?),
            Condition::Let(pattern, expr) => {
                let value = self.pattern_value(expr, None, true)?;
                CheckedCondition::Let(
                    self.pattern_for_value(pattern, &value.ty, &value, false)?,
                    value,
                )
            }
        })
    }

    fn arm(
        &mut self,
        arm: &ast::Arm,
        ty: &Type,
        expected: Option<&Type>,
        source: Option<&CheckedExpr>,
    ) -> Result<CheckedArm> {
        self.scopes.push(BTreeMap::new());
        let start = self.locals.len();
        let pattern = match source {
            Some(source) => self.pattern_for_value(&arm.pattern, ty, source, false)?,
            None => self.pattern(&arm.pattern, ty, false)?,
        };
        let guard_bindings: Vec<_> = (start..self.locals.len())
            .map(LocalId)
            .filter(|id| !self.locals[id.0].ty.is_copy(self.program()))
            .collect();
        self.guard_bindings.extend(guard_bindings.iter().copied());
        let guard = arm
            .guard
            .as_ref()
            .map(|expr| self.expr(expr, Some(&Type::Bool)))
            .transpose()?;
        for id in guard_bindings {
            self.guard_bindings.remove(&id);
        }
        let body = self.value(&arm.body, expected)?;
        self.scopes.pop();
        Ok(CheckedArm {
            pattern,
            guard,
            body,
            cleanup: Vec::new(),
        })
    }

    fn project(
        &mut self,
        base: CheckedExpr,
        projection: Projection,
        ty: Type,
        span: Span,
        expected: Option<&Type>,
    ) -> Result<CheckedExpr> {
        expect(self.program(), span, &ty, expected)?;
        let kind = match base {
            CheckedExpr {
                kind: C::Place(mut place),
                acquisition: None,
                ..
            } => {
                place.span = span;
                place.ty = ty.clone();
                place.projections.push(projection);
                C::Place(place)
            }
            base => C::Project(Box::new(base), projection),
        };
        Ok(self.node(span, ty, kind))
    }

    fn writable(&self, place: &CheckedPlace) -> Result<()> {
        let local = &self.locals[place.root.0];
        let mut ty = local.ty.clone();
        let mut writable = local.mutable;
        for part in &place.projections {
            ty = match (part, ty) {
                (Projection::Index(_), Type::Span(elem)) => {
                    writable = false;
                    *elem
                }
                (Projection::Index(_), Type::MutSpan(elem) | Type::Array { elem, .. }) => *elem,
                (Projection::Field(i), Type::Struct(id)) => {
                    self.program().structs[id.0].fields[*i].ty.clone()
                }
                (Projection::Field(i), Type::Tuple(fields)) => fields[*i].clone(),
                _ => unreachable!("checked projection"),
            };
        }
        if writable {
            return Ok(());
        }
        let mut error =
            Diagnostic::invalid("V1003", "cannot mutate an immutable place").at(place.span);
        error
            .related
            .push((local.span, "binding declared here".into()));
        Err(error)
    }
}

fn untyped_number(expr: &ast::Expr) -> bool {
    match &expr.kind {
        E::Group(expr) | E::Unary("-", expr) => untyped_number(expr),
        E::Literal(Literal::Integer { suffix: None, .. } | Literal::Float { suffix: None, .. }) => {
            true
        }
        _ => false,
    }
}

impl Body<'_, '_> {
    fn nominal_expr(&self, expr: &ast::Expr) -> Result<Option<Type>> {
        Ok(match self.lookup(expr)? {
            Some(Binding::Declaration(id)) => match self.checker.declarations[&id] {
                Declaration::Struct(id) => Some(Type::Struct(id)),
                Declaration::Enum(id) => Some(Type::Enum(id)),
                _ => None,
            },
            _ => None,
        })
    }

    fn named(&mut self, expr: &ast::Expr, expected: Option<&Type>) -> Result<CheckedExpr> {
        if let Some(Binding::Declaration(id)) = self.lookup(expr)?
            && let Declaration::Const(id) = self.checker.declarations[&id]
        {
            let ty = self.program().consts[id.0].ty.clone();
            expect(self.program(), expr.span, &ty, expected)?;
            return Ok(self.node(expr.span, ty, C::Const(id)));
        }
        if matches!(&expr.kind, E::Case(_) | E::Name(_)) {
            return self.construct_variant(expr, Vec::new(), expected);
        }
        Err(invalid(expr.span, "expected a value"))
    }

    fn field(&self, ty: &Type, name: &str, span: Span) -> Result<(usize, Type)> {
        match ty {
            Type::Struct(id) => {
                let s = &self.program().structs[id.0];
                let (index, field) = self.visible_field(&s.fields, s.span, name, span)?;
                Ok((index, field.ty.clone()))
            }
            Type::Tuple(types) => {
                let index = name
                    .parse::<usize>()
                    .ok()
                    .filter(|i| *i < types.len())
                    .ok_or_else(|| invalid(span, "unknown tuple field"))?;
                Ok((index, types[index].clone()))
            }
            _ => Err(invalid(span, "type has no fields")),
        }
    }

    fn visible_field<'t>(
        &self,
        fields: &'t [CheckedField],
        owner: Span,
        name: &str,
        span: Span,
    ) -> Result<(usize, &'t CheckedField)> {
        let (index, field) = fields
            .iter()
            .enumerate()
            .find(|(_, field)| field.name == name)
            .ok_or_else(|| invalid(span, format!("unknown field {name}")))?;
        if !field.is_pub && self.checker.module(owner.file) != self.checker.module(span.file) {
            return Err(invalid(span, format!("field {name} is private")));
        }
        Ok((index, field))
    }

    fn record(
        &mut self,
        constructor: &ast::Expr,
        args: &[ast::Argument],
        expected: Option<&Type>,
        span: Span,
    ) -> Result<CheckedExpr> {
        if let Some(Type::Struct(id)) = self.nominal_expr(constructor)? {
            let s = &self.program().structs[id.0];
            let fields = s.fields.clone();
            let owner = s.span;
            let values = self.record_values(&fields, owner, args, span)?;
            let ty = Type::Struct(id);
            expect(self.program(), span, &ty, expected)?;
            return Ok(self.node(span, ty, C::Record(id, values)));
        }
        let (ty, id, payload, owner) = self.variant_expr(constructor, expected)?;
        let VariantPayload::Record(fields) = payload else {
            return Err(invalid(span, "constructor does not have record fields"));
        };
        let values = self.record_values(&fields, owner, args, span)?;
        expect(self.program(), span, &ty, expected)?;
        Ok(self.node(span, ty, C::Variant(id, values)))
    }

    fn record_values(
        &mut self,
        fields: &[CheckedField],
        owner: Span,
        args: &[ast::Argument],
        span: Span,
    ) -> Result<Vec<(usize, CheckedExpr)>> {
        let mut seen = BTreeSet::new();
        let mut values = Vec::new();
        for arg in args {
            let name = arg.name.as_deref().unwrap();
            let (index, field) = self.visible_field(fields, owner, name, arg.value.span)?;
            if !seen.insert(index) {
                return Err(invalid(arg.value.span, format!("duplicate field {name}")));
            }
            let value = self.value(&arg.value, Some(&field.ty))?;
            values.push((index, value));
        }
        if fields.len() != values.len() {
            return Err(invalid(span, "record literal must initialize every field"));
        }
        Ok(values)
    }

    fn variant_expr(
        &self,
        expr: &ast::Expr,
        expected: Option<&Type>,
    ) -> Result<(Type, VariantId, VariantPayload, Span)> {
        match &expr.kind {
            E::Case(name) => self.variant(expected, name, expr.span),
            E::Name(name) if self.lookup(expr)?.is_none() => {
                self.variant(expected, name, expr.span)
            }
            E::Field(base, name) => {
                let ty = self.nominal_expr(base)?;
                self.variant(ty.as_ref(), name, expr.span)
            }
            _ => Err(invalid(expr.span, "expected a variant constructor")),
        }
    }

    fn variant(
        &self,
        ty: Option<&Type>,
        name: &str,
        span: Span,
    ) -> Result<(Type, VariantId, VariantPayload, Span)> {
        let ty = ty.ok_or_else(|| {
            invalid(
                span,
                format!("{name} requires a contextual enum or wrapper type"),
            )
        })?;
        let tuple = |ty: &Type| VariantPayload::Tuple(vec![ty.clone()]);
        let (id, payload, owner) = match (ty, name) {
            (Type::Enum(id), _) => {
                let e = &self.program().enums[id.0];
                let (index, variant) = e
                    .variants
                    .iter()
                    .enumerate()
                    .find(|(_, v)| v.name == name)
                    .ok_or_else(|| invalid(span, format!("unknown enum variant {name}")))?;
                (VariantId::Enum(*id, index), variant.payload.clone(), e.span)
            }
            (Type::Option(_), "None") => (VariantId::None, VariantPayload::Unit, span),
            (Type::Option(elem), "Some") => (VariantId::Some, tuple(elem), span),
            (Type::Result { ok, .. }, "Ok") => (VariantId::Ok, tuple(ok), span),
            (Type::Result { err, .. }, "Err") => (VariantId::Err, tuple(err), span),
            _ => {
                return Err(invalid(
                    span,
                    format!(
                        "invalid variant {name} for {}",
                        ty.display_name(self.program())
                    ),
                ));
            }
        };
        Ok((ty.clone(), id, payload, owner))
    }

    fn construct_variant(
        &mut self,
        constructor: &ast::Expr,
        args: Vec<&ast::Expr>,
        expected: Option<&Type>,
    ) -> Result<CheckedExpr> {
        let span = constructor
            .span
            .join(args.last().map_or(constructor.span, |arg| arg.span));
        // Some carries enough information to infer its wrapper without context.
        if expected.is_none()
            && matches!(&constructor.kind, E::Name(name) | E::Case(name) if name == "Some")
            && let [source] = args.as_slice()
        {
            let value = self.value(source, None)?;
            return Ok(self.node(
                span,
                Type::Option(Box::new(value.ty.clone())),
                C::Variant(VariantId::Some, vec![(0, value)]),
            ));
        }
        let (ty, id, payload, _) = self.variant_expr(constructor, expected)?;
        expect(self.program(), span, &ty, expected)?;
        let types = match payload {
            VariantPayload::Unit => Vec::new(),
            VariantPayload::Tuple(types) => types,
            VariantPayload::Record(_) => {
                return Err(invalid(span, "variant requires named fields"));
            }
        };
        if args.len() != types.len() {
            return Err(invalid(span, "incorrect variant arity"));
        }
        let values = args
            .into_iter()
            .zip(&types)
            .enumerate()
            .map(|(i, (arg, ty))| Ok((i, self.value(arg, Some(ty))?)))
            .collect::<Result<_>>()?;
        Ok(self.node(span, ty, C::Variant(id, values)))
    }

    fn call(
        &mut self,
        callee: &ast::Expr,
        args: &[ast::Argument],
        expected: Option<&Type>,
        span: Span,
    ) -> Result<CheckedExpr> {
        let binding = self.lookup(callee)?;
        let (ty, kind) = match binding {
            Some(Binding::Declaration(id)) => {
                let Declaration::Function(id) = self.checker.declarations[&id] else {
                    return Err(invalid(callee.span, "declaration is not a function"));
                };
                self.function_call(id, None, args, span)?
            }
            _ => {
                let positional = || {
                    args.iter()
                        .map(|arg| {
                            if arg.name.is_some() {
                                Err(invalid(arg.value.span, "expected a positional argument"))
                            } else {
                                Ok(&arg.value)
                            }
                        })
                        .collect::<Result<Vec<_>>>()
                };
                match &callee.kind {
                    E::Field(base, name) => {
                        if let Some(owner) = self.nominal_expr(base)? {
                            if let Some(id) = self.inherent(&owner, name, span)? {
                                self.function_call(id, None, args, span)?
                            } else {
                                let mut expr =
                                    self.construct_variant(callee, positional()?, expected)?;
                                expr.span = span;
                                return Ok(expr);
                            }
                        } else if let E::Name(target) = &base.kind
                            && self.lookup(base)?.is_none()
                            && self.find_local(target).is_none()
                            && let Some(target) = scalar(target)
                            && matches!(name.as_str(), "from" | "try_from")
                        {
                            self.convert(target, name == "try_from", &positional()?, span)?
                        } else {
                            let base = self.expr(base, None)?;
                            if let Some(id) = self.inherent(&base.ty, name, span)? {
                                self.function_call(id, Some(base), args, span)?
                            } else {
                                self.method(base, name, &positional()?, span)?
                            }
                        }
                    }
                    E::Name(name)
                        if (binding.is_none() && self.find_local(name).is_none()
                            || matches!(binding, Some(Binding::Standard(_))))
                            && matches!(name.as_str(), "assert" | "drop" | "min" | "max") =>
                    {
                        self.builtin(name, &positional()?, expected, span)?
                    }
                    E::Case(_) | E::Name(_) if binding.is_none() => {
                        let mut expr = self.construct_variant(callee, positional()?, expected)?;
                        expr.span = span;
                        return Ok(expr);
                    }
                    _ => return Err(invalid(callee.span, "unresolved callable")),
                }
            }
        };
        expect(self.program(), span, &ty, expected)?;
        Ok(self.node(span, ty, kind))
    }

    fn inherent(&self, ty: &Type, name: &str, span: Span) -> Result<Option<FnId>> {
        let method = self
            .program()
            .functions
            .iter()
            .enumerate()
            .find(|(_, f)| f.inherent_on.as_ref() == Some(ty) && f.name == name);
        let Some((id, method)) = method else {
            return Ok(None);
        };
        if !method.is_pub && self.checker.module(method.span.file) != self.checker.module(span.file)
        {
            return Err(invalid(span, format!("method {name} is private")));
        }
        Ok(Some(FnId(id)))
    }

    fn function_call(
        &mut self,
        id: FnId,
        receiver: Option<CheckedExpr>,
        args: &[ast::Argument],
        span: Span,
    ) -> Result<(Type, C)> {
        let f = &self.program().functions[id.0];
        let ty = f.call_type();
        let params = f.params.clone();
        let mut checked = Vec::new();
        let mut used = BTreeSet::new();
        if let Some(mut value) = receiver {
            let param = params
                .first()
                .filter(|p| p.name == "self")
                .ok_or_else(|| invalid(span, "associated function requires a type name"))?;
            let acquisition = match param.intent {
                ParamIntent::Read => Acquisition::Read,
                ParamIntent::Mut => {
                    self.writable_expr(&value)?;
                    Acquisition::Mut
                }
                ParamIntent::Take if value.ty.is_copy(self.program()) => Acquisition::Copy,
                ParamIntent::Take => {
                    value = self.own(value)?;
                    Acquisition::Move
                }
            };
            checked.push(CheckedArgument {
                parameter: 0,
                acquisition,
                value,
            });
            used.insert(0);
        }
        let offset = checked.len();
        if params.len() != args.len() + offset {
            return Err(invalid(span, "incorrect number of arguments"));
        }
        for (position, arg) in args.iter().enumerate() {
            let index = match &arg.name {
                Some(name) => params.iter().position(|p| &p.name == name).ok_or_else(|| {
                    invalid(arg.value.span, format!("unknown parameter label {name}"))
                })?,
                None => position + offset,
            };
            if !used.insert(index) {
                return Err(invalid(arg.value.span, "parameter supplied twice"));
            }
            let p = &params[index];
            checked.push(self.argument(&arg.value, index, p.intent, Some(&p.ty))?);
        }
        Ok((ty, C::Call(CallTarget::Function(id), checked)))
    }

    fn argument(
        &mut self,
        source: &ast::Expr,
        parameter: usize,
        intent: ParamIntent,
        expected: Option<&Type>,
    ) -> Result<CheckedArgument> {
        let (source, written) = argument_intent(source);
        if (intent == ParamIntent::Mut && written != Some(ParamIntent::Mut))
            || written.is_some_and(|written| written != intent)
        {
            return Err(Diagnostic::invalid(
                "V1003",
                "argument intent does not match the parameter; exclusive access requires mut",
            )
            .at(source.span));
        }
        let view = matches!(
            (intent, expected),
            (ParamIntent::Read, Some(Type::Span(_))) | (ParamIntent::Mut, Some(Type::MutSpan(_)))
        );
        let array = if view && let Some(Type::Span(elem) | Type::MutSpan(elem)) = expected {
            let len = match &source.kind {
                E::Array(items) => Some(items.len() as u64),
                E::Repeat(_, len) => Some(self.checker.length(len)?),
                _ => None,
            };
            len.map(|len| Type::Array {
                elem: elem.clone(),
                len,
            })
        } else {
            None
        };
        let hint = if view { array.as_ref() } else { expected };
        let mut value = self.expr(source, hint)?;
        let coercion = match (intent, expected, &value.ty) {
            (ParamIntent::Read, Some(Type::Span(want)), Type::Array { elem, .. })
                if elem == want =>
            {
                Some(Acquisition::Span)
            }
            (ParamIntent::Mut, Some(Type::MutSpan(want)), Type::Array { elem, .. })
                if elem == want =>
            {
                Some(Acquisition::MutSpan)
            }
            _ => None,
        };
        if coercion.is_none() {
            expect(self.program(), source.span, &value.ty, expected)?;
        }
        let acquisition = match intent {
            ParamIntent::Read => coercion.unwrap_or(Acquisition::Read),
            ParamIntent::Mut => {
                let place = value
                    .place()
                    .ok_or_else(|| invalid(value.span, "mut argument requires a writable place"))?;
                self.writable(place)?;
                coercion.unwrap_or(Acquisition::Mut)
            }
            ParamIntent::Take if value.ty.is_copy(self.program()) => Acquisition::Copy,
            ParamIntent::Take => {
                if value.place().is_some() && written != Some(ParamIntent::Take) {
                    return Err(Diagnostic::invalid(
                        "V1002",
                        "passing a named affine value requires take",
                    )
                    .at(value.span));
                }
                value = self.own(value)?;
                Acquisition::Move
            }
        };
        if value.place().is_some() && acquisition == Acquisition::Copy {
            value.acquisition = Some(Acquisition::Copy);
        }
        Ok(CheckedArgument {
            parameter,
            acquisition,
            value,
        })
    }

    fn builtin(
        &mut self,
        name: &str,
        args: &[&ast::Expr],
        expected: Option<&Type>,
        span: Span,
    ) -> Result<(Type, C)> {
        let (ty, op, values) = match (name, args) {
            ("assert", [arg]) => (
                Type::Void,
                BuiltinOp::Assert,
                vec![self.argument(arg, 0, ParamIntent::Read, Some(&Type::Bool))?],
            ),
            ("drop", [arg]) => (
                Type::Void,
                BuiltinOp::Drop,
                vec![self.argument(arg, 0, ParamIntent::Take, None)?],
            ),
            ("min" | "max", [left, right]) => {
                let (left, right) =
                    if expected.is_none() && untyped_number(left) && !untyped_number(right) {
                        let right = self.argument(right, 1, ParamIntent::Read, None)?;
                        (
                            self.argument(left, 0, ParamIntent::Read, Some(&right.value.ty))?,
                            right,
                        )
                    } else {
                        let left = self.argument(left, 0, ParamIntent::Read, expected)?;
                        let right =
                            self.argument(right, 1, ParamIntent::Read, Some(&left.value.ty))?;
                        (left, right)
                    };
                if left.value.ty.integer_bounds().is_none() {
                    return Err(invalid(span, "min and max require integer operands"));
                }
                (
                    left.value.ty.clone(),
                    if name == "min" {
                        BuiltinOp::Min
                    } else {
                        BuiltinOp::Max
                    },
                    vec![left, right],
                )
            }
            _ => return Err(invalid(span, "incorrect number of builtin arguments")),
        };
        Ok((ty, C::Call(CallTarget::Builtin(op), values)))
    }

    fn convert(
        &mut self,
        target: Type,
        fallible: bool,
        args: &[&ast::Expr],
        span: Span,
    ) -> Result<(Type, C)> {
        let [arg] = args else {
            return Err(invalid(span, "conversion requires one operand"));
        };
        let argument = self.argument(arg, 0, ParamIntent::Read, None)?;
        if target.integer_bounds().is_none() || argument.value.ty.integer_bounds().is_none() {
            return Err(invalid(
                span,
                "expected integer types for scalar conversion",
            ));
        }
        let ty = if fallible {
            Type::result(target.clone(), Type::NumericError)
        } else {
            target.clone()
        };
        Ok((
            ty,
            C::Call(
                CallTarget::Builtin(BuiltinOp::Convert { target, fallible }),
                vec![argument],
            ),
        ))
    }

    fn method(
        &mut self,
        base: CheckedExpr,
        name: &str,
        args: &[&ast::Expr],
        span: Span,
    ) -> Result<(Type, C)> {
        let elem = base.ty.element();
        let sequence = elem.is_some() || base.ty == Type::Str;
        let range = Type::Range(Box::new(Type::Int));
        let (op, ty, access, parameter) = match name {
            "len" if sequence => (BuiltinOp::Len, Type::Int, Acquisition::Read, None),
            "is_empty" if sequence => (BuiltinOp::IsEmpty, Type::Bool, Acquisition::Read, None),
            "span"
                if matches!(
                    base.ty,
                    Type::Array { .. } | Type::Span(_) | Type::MutSpan(_)
                ) =>
            {
                (
                    BuiltinOp::Span,
                    Type::Span(Box::new(elem.unwrap().clone())),
                    Acquisition::Span,
                    None,
                )
            }
            "as_span" if matches!(base.ty, Type::MutSpan(_)) => (
                BuiltinOp::Span,
                Type::Span(Box::new(elem.unwrap().clone())),
                Acquisition::Span,
                None,
            ),
            "span_mut" if matches!(base.ty, Type::Array { .. } | Type::MutSpan(_)) => (
                BuiltinOp::SpanMut,
                Type::MutSpan(Box::new(elem.unwrap().clone())),
                Acquisition::MutSpan,
                None,
            ),
            "as_bytes" if base.ty == Type::Str => (
                BuiltinOp::AsBytes,
                Type::Span(Box::new(Type::U8)),
                Acquisition::Read,
                None,
            ),
            "get" if sequence => {
                let elem = elem.cloned().unwrap_or(Type::U8);
                if !elem.is_copy(self.program()) {
                    return Err(invalid(span, "get requires a Copy element"));
                }
                (
                    BuiltinOp::Get,
                    Type::Option(Box::new(elem)),
                    Acquisition::Read,
                    Some(&Type::Int),
                )
            }
            "slice" | "try_slice" if sequence => {
                let access = if matches!(base.ty, Type::MutSpan(_)) {
                    Acquisition::MutSpan
                } else if matches!(base.ty, Type::Array { .. }) {
                    Acquisition::Span
                } else {
                    Acquisition::Read
                };
                let ty = match &base.ty {
                    Type::Array { elem, .. } => Type::Span(elem.clone()),
                    ty => ty.clone(),
                };
                let fallible = name == "try_slice";
                let ty = if fallible {
                    Type::result(ty, Type::SliceError)
                } else {
                    ty
                };
                (BuiltinOp::Slice { fallible }, ty, access, Some(&range))
            }
            "split_at" if elem.is_some() => {
                let (ty, access) = if matches!(base.ty, Type::MutSpan(_)) {
                    (base.ty.clone(), Acquisition::MutSpan)
                } else {
                    (
                        Type::Span(Box::new(elem.unwrap().clone())),
                        Acquisition::Span,
                    )
                };
                (
                    BuiltinOp::SplitAt,
                    Type::Tuple(vec![ty.clone(), ty]),
                    access,
                    Some(&Type::Int),
                )
            }
            _ if elem == Some(&Type::U8) && matches!(base.ty, Type::Span(_) | Type::MutSpan(_)) => {
                let (name, fallible) = name
                    .strip_prefix("try_")
                    .map_or((name, false), |name| (name, true));
                let (width, scalar) = match name {
                    "read_u16_be" | "read_u16_le" => (2, Type::U16),
                    "read_u32_be" | "read_u32_le" => (4, Type::U32),
                    "read_u64_be" | "read_u64_le" => (8, Type::U64),
                    _ => return Err(invalid(span, format!("unknown method {name}"))),
                };
                let ty = if fallible {
                    Type::result(scalar, Type::SliceError)
                } else {
                    scalar
                };
                (
                    BuiltinOp::ReadEndian {
                        width,
                        little: name.ends_with("_le"),
                        fallible,
                    },
                    ty,
                    Acquisition::Read,
                    Some(&Type::Int),
                )
            }
            _ => {
                return Err(invalid(
                    span,
                    format!(
                        "unknown method {name} for {}",
                        base.ty.display_name(self.program())
                    ),
                ));
            }
        };
        if matches!(access, Acquisition::Mut | Acquisition::MutSpan) {
            self.writable_expr(&base)?;
        }
        let mut values = vec![CheckedArgument {
            parameter: 0,
            acquisition: access,
            value: base,
        }];
        match (parameter, args) {
            (None, []) => {}
            (Some(ty), [arg]) => values.push(self.argument(arg, 1, ParamIntent::Read, Some(ty))?),
            _ => return Err(invalid(span, "incorrect method arity")),
        }
        Ok((ty, C::Call(CallTarget::Builtin(op), values)))
    }
}

fn projects_through_span(expr: &CheckedExpr) -> bool {
    let mut current = expr;
    while let C::Project(base, part) = &current.kind {
        if matches!(part, Projection::Index(_))
            && matches!(base.ty, Type::Span(_) | Type::MutSpan(_))
        {
            return true;
        }
        current = base;
    }
    false
}

fn argument_intent(source: &ast::Expr) -> (&ast::Expr, Option<ParamIntent>) {
    match &source.kind {
        E::Unary("mut", inner) => (inner, Some(ParamIntent::Mut)),
        E::Unary("take", inner) => (inner, Some(ParamIntent::Take)),
        E::Group(inner) => argument_intent(inner),
        _ => (source, None),
    }
}

impl Body<'_, '_> {
    fn pattern(
        &mut self,
        pattern: &ast::Pattern,
        ty: &Type,
        mutable: bool,
    ) -> Result<CheckedPattern> {
        let mut names = BTreeSet::new();
        self.pattern_inner(pattern, ty, mutable, &mut names)
    }

    fn pattern_inner(
        &mut self,
        pattern: &ast::Pattern,
        ty: &Type,
        mutable: bool,
        names: &mut BTreeSet<String>,
    ) -> Result<CheckedPattern> {
        let span = pattern.span;
        let kind = match &pattern.kind {
            P::Wildcard => Pat::Wildcard,
            P::Literal(lit) | P::Negative(lit) => {
                let (actual, val) =
                    literal(lit, Some(ty), matches!(pattern.kind, P::Negative(_)), span)?;
                expect(self.program(), span, &actual, Some(ty))?;
                Pat::Literal(val)
            }
            P::Path {
                contextual: false,
                names: path,
            } if path.len() == 1 && path[0] != "None" => {
                let name = &path[0];
                if !names.insert(name.clone()) {
                    return Err(invalid(span, "duplicate pattern binding"));
                }
                Pat::Bind(self.local(name, ty.clone(), mutable, span))
            }
            P::Path { .. } | P::Constructor(..) => {
                let (head, parts) = match &pattern.kind {
                    P::Constructor(head, args) => (head.as_ref(), args.as_slice()),
                    _ => (pattern, &[][..]),
                };
                let (_, variant, payload, _) = self.pattern_variant(head, ty)?;
                let types = match payload {
                    VariantPayload::Unit => Vec::new(),
                    VariantPayload::Tuple(types) => types,
                    _ => return Err(invalid(span, "variant requires a record pattern")),
                };
                if parts.len() != types.len() {
                    return Err(invalid(span, "incorrect variant pattern arity"));
                }
                let parts = parts
                    .iter()
                    .zip(&types)
                    .enumerate()
                    .map(|(i, (part, ty))| Ok((i, self.pattern_inner(part, ty, mutable, names)?)))
                    .collect::<Result<_>>()?;
                Pat::Variant(variant, parts)
            }
            P::Tuple(parts) => {
                let Type::Tuple(types) = ty else {
                    return Err(invalid(span, "tuple pattern requires a tuple"));
                };
                if parts.len() != types.len() {
                    return Err(invalid(span, "incorrect tuple pattern arity"));
                }
                Pat::Tuple(
                    parts
                        .iter()
                        .zip(types)
                        .map(|(part, ty)| self.pattern_inner(part, ty, mutable, names))
                        .collect::<Result<_>>()?,
                )
            }
            P::Record(head, parts) => {
                let (fields, owner, variant) = if let Type::Struct(id) = ty {
                    let P::Path {
                        contextual: false,
                        names: path,
                    } = &head.kind
                    else {
                        return Err(invalid(head.span, "expected a struct name"));
                    };
                    let binding = self
                        .checker
                        .lookup(head.span, path.iter().map(String::as_str))?;
                    if !matches!(binding, Some(Binding::Declaration(decl)) if matches!(self.checker.declarations[&decl], Declaration::Struct(found) if found == *id))
                    {
                        return Err(invalid(
                            head.span,
                            "record pattern names a different struct",
                        ));
                    }
                    let s = &self.program().structs[id.0];
                    (s.fields.clone(), s.span, None)
                } else {
                    let (_, variant, payload, owner) = self.pattern_variant(head, ty)?;
                    let VariantPayload::Record(fields) = payload else {
                        return Err(invalid(span, "expected a record payload"));
                    };
                    (fields, owner, Some(variant))
                };
                let mut seen = BTreeSet::new();
                let mut rest = false;
                let mut values = Vec::new();
                for (name, pat) in parts {
                    if matches!(pat.kind, P::Rest) {
                        if rest {
                            return Err(invalid(pat.span, "duplicate rest pattern"));
                        }
                        rest = true;
                        continue;
                    }
                    let (index, field) = self.visible_field(&fields, owner, name, pat.span)?;
                    if !seen.insert(index) {
                        return Err(invalid(pat.span, "duplicate field pattern"));
                    }
                    values.push((index, self.pattern_inner(pat, &field.ty, mutable, names)?));
                }
                if !rest && fields.len() != values.len() {
                    return Err(invalid(span, "record pattern needs every field or .."));
                }
                match (ty, variant) {
                    (Type::Struct(id), _) => Pat::Record(*id, values),
                    (_, Some(id)) => Pat::Variant(id, values),
                    _ => unreachable!(),
                }
            }
            _ => return Err(unsupported(span, "pattern")),
        };
        Ok(CheckedPattern {
            ty: ty.clone(),
            span,
            kind,
        })
    }

    fn pattern_variant(
        &self,
        head: &ast::Pattern,
        expected: &Type,
    ) -> Result<(Type, VariantId, VariantPayload, Span)> {
        let P::Path { contextual, names } = &head.kind else {
            return Err(invalid(head.span, "expected a variant name"));
        };
        let (name, prefix) = names.split_last().unwrap();
        if !*contextual && !prefix.is_empty() {
            let Some(Binding::Declaration(id)) = self
                .checker
                .lookup(head.span, prefix.iter().map(String::as_str))?
            else {
                return Err(invalid(head.span, "unknown enum in pattern"));
            };
            if !matches!((self.checker.declarations[&id], expected), (Declaration::Enum(id), Type::Enum(want)) if id == *want)
            {
                return Err(invalid(head.span, "pattern names a different enum"));
            }
        }
        self.variant(Some(expected), name, head.span)
    }

    fn irrefutable(&self, pattern: &CheckedPattern) -> bool {
        covered(self.program(), &[&pattern.ty], &[vec![Some(pattern)]])
    }

    fn exhaustive(&self, ty: &Type, arms: &[CheckedArm], span: Span) -> Result<()> {
        let rows: Vec<_> = arms
            .iter()
            .filter(|arm| arm.guard.is_none())
            .map(|arm| vec![Some(&arm.pattern)])
            .collect();
        if covered(self.program(), &[ty], &rows) {
            Ok(())
        } else {
            Err(invalid(span, "non-exhaustive match"))
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Constructor {
    Variant(VariantId),
    Product,
    Bool(bool),
}

fn covered(
    program: &CheckedProgram,
    types: &[&Type],
    rows: &[Vec<Option<&CheckedPattern>>],
) -> bool {
    if rows.is_empty() {
        return matches!(types.first(), Some(Type::Never));
    }
    if rows
        .iter()
        .any(|row| row.iter().all(|pattern| wildcard(*pattern)))
    {
        return true;
    }
    let Some((first, rest)) = types.split_first() else {
        return true;
    };
    let variants = match first {
        Type::Option(ty) => vec![
            (Constructor::Variant(VariantId::None), vec![]),
            (Constructor::Variant(VariantId::Some), vec![ty.as_ref()]),
        ],
        Type::Result { ok, err } => vec![
            (Constructor::Variant(VariantId::Ok), vec![ok.as_ref()]),
            (Constructor::Variant(VariantId::Err), vec![err.as_ref()]),
        ],
        Type::Enum(id) => program.enums[id.0]
            .variants
            .iter()
            .enumerate()
            .map(|(i, v)| {
                (
                    Constructor::Variant(VariantId::Enum(*id, i)),
                    payload_types(&v.payload),
                )
            })
            .collect(),
        Type::Struct(id) => vec![(
            Constructor::Product,
            program.structs[id.0].fields.iter().map(|f| &f.ty).collect(),
        )],
        Type::Tuple(types) => vec![(Constructor::Product, types.iter().collect())],
        Type::Bool => vec![
            (Constructor::Bool(false), vec![]),
            (Constructor::Bool(true), vec![]),
        ],
        Type::Never => return true,
        _ => {
            let rows: Vec<_> = rows
                .iter()
                .filter(|row| wildcard(row[0]))
                .map(|row| row[1..].to_vec())
                .collect();
            return !rows.is_empty() && covered(program, rest, &rows);
        }
    };
    variants.into_iter().all(|(tag, mut fields)| {
        let rows: Vec<_> = rows
            .iter()
            .filter_map(|row| {
                let mut expanded = vec![None; fields.len()];
                if let Some(pattern) = row[0].filter(|p| !wildcard(Some(p))) {
                    match &pattern.kind {
                        Pat::Variant(id, values) if tag == Constructor::Variant(*id) => {
                            for (index, value) in values {
                                expanded[*index] = Some(value);
                            }
                        }
                        Pat::Tuple(values) if tag == Constructor::Product => {
                            expanded
                                .iter_mut()
                                .zip(values)
                                .for_each(|(field, value)| *field = Some(value));
                        }
                        Pat::Record(_, values) if tag == Constructor::Product => {
                            for (index, value) in values {
                                expanded[*index] = Some(value);
                            }
                        }
                        Pat::Literal(Constant::Bool(value)) if tag == Constructor::Bool(*value) => {
                        }
                        _ => return None,
                    }
                }
                expanded.extend_from_slice(&row[1..]);
                Some(expanded)
            })
            .collect();
        fields.extend_from_slice(rest);
        covered(program, &fields, &rows)
    })
}

fn wildcard(pattern: Option<&CheckedPattern>) -> bool {
    pattern.is_none_or(|p| matches!(p.kind, Pat::Wildcard | Pat::Bind(_)))
}
