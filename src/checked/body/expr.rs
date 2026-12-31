use super::call::{CallHint, argument_intent};
use super::*;
use crate::syntax::lexer::Literal;

impl Body<'_, '_> {
    pub(super) fn sequence_view(
        base: &CheckedExpr,
        elem: Type,
        exclusive: bool,
    ) -> Result<(Type, Acquisition)> {
        if !exclusive {
            return Ok((Type::Span(Box::new(elem)), Acquisition::Span));
        }
        if matches!(base.ty, Type::Span(_)) {
            return Err(
                Diagnostic::invalid("V1003", "cannot borrow a shared view exclusively")
                    .at(base.span),
            );
        }
        Ok((Type::MutSpan(Box::new(elem)), Acquisition::MutSpan))
    }

    fn range_projection(
        &mut self,
        base: CheckedExpr,
        elem: Type,
        range: Option<CheckedExpr>,
        exclusive: bool,
        span: Span,
        expected: Option<&Type>,
    ) -> Result<CheckedExpr> {
        let (ty, acquisition) = Self::sequence_view(&base, elem, exclusive)?;
        if exclusive {
            self.reborrow_receiver(&base)?;
        }
        let mut args = vec![CheckedArgument {
            parameter: 0,
            acquisition,
            value: base,
        }];
        let op = if let Some(range) = range {
            args.push(CheckedArgument {
                parameter: 1,
                acquisition: Acquisition::Read,
                value: range,
            });
            BuiltinOp::Slice { fallible: false }
        } else if exclusive {
            BuiltinOp::SpanMut
        } else {
            BuiltinOp::Span
        };
        self.finish_expr(span, ty, C::Call(CallTarget::Builtin(op), args), expected)
    }

    fn exclusive_projection(
        &mut self,
        source: &ast::Expr,
        expected: Option<&Type>,
        span: Span,
    ) -> Result<CheckedExpr> {
        if argument_intent(source).1 == Some(ParamIntent::Mut) {
            return Err(invalid(source.span, "duplicate mut on a projection"));
        }
        if let E::Propagate(inner) = &source.kind {
            self.ensure_transfer(span)?;
            let view = self.exclusive_projection(inner, None, inner.span)?;
            let value = self.acquire_sum_value(view)?;
            return self.propagate_value(value, expected, span);
        }
        let mut expr = self.expr_with_access(source, expected, true)?;
        if !self.is_exclusive_projection(&expr)
            && Self::column_acquisition(&expr) != Some(Acquisition::MutSpan)
        {
            return Err(invalid(
                span,
                "mut requires a writable range, table column, or lending operation",
            ));
        }
        expr.span = span;
        Ok(expr)
    }

    pub(super) fn is_exclusive_projection(&self, value: &CheckedExpr) -> bool {
        match &value.kind {
            C::Call(
                CallTarget::Builtin(
                    BuiltinOp::SpanMut
                    | BuiltinOp::Slice { .. }
                    | BuiltinOp::SplitAt
                    | BuiltinOp::Table(TableOp::SpanMut | TableOp::SplitAt),
                ),
                args,
            ) => matches!(args[0].acquisition, Acquisition::MutSpan | Acquisition::Mut),
            C::Call(CallTarget::Builtin(BuiltinOp::Gpu(super::super::gpu::GpuOp::SpanMut)), _) => {
                true
            }
            C::Call(CallTarget::Function(id, _), _) => {
                self.program().functions[id.0].builtin_projection_intent()
                    == Some(ProjectionIntent::Mut)
            }
            _ => false,
        }
    }

    pub(super) fn coerce_expr(
        &mut self,
        mut value: CheckedExpr,
        expected: Option<&Type>,
    ) -> Result<CheckedExpr> {
        // In a void block a final call without a semicolon is a tail. Give
        // the same actionable diagnostic as the discarded statement form.
        if expected == Some(&Type::Void) && !matches!(value.ty, Type::Void | Type::Never) {
            self.check_must_use(&value)?;
        }
        if let Some(expected) = expected
            && expected.boxed_callable().is_some()
        {
            return self.erase_owner(value, expected);
        }
        if expected.is_some_and(|ty| self.normalize(ty) == Type::Str) {
            value = self.borrow_str(value);
        }
        if let Some(Type::Callable(want)) = expected {
            self.require_callback_actions(&value.ty, want);
        }
        self.expect(value.span, &value.ty, expected)?;
        Ok(value)
    }

    pub(super) fn finish_expr(
        &mut self,
        span: Span,
        ty: Type,
        kind: C,
        expected: Option<&Type>,
    ) -> Result<CheckedExpr> {
        let value = self.node(span, ty, kind);
        self.coerce_expr(value, expected)
    }

    pub(super) fn value(
        &mut self,
        expr: &ast::Expr,
        expected: Option<&Type>,
    ) -> Result<CheckedExpr> {
        let expr = self.expr(expr, expected)?;
        self.own(expr)
    }

    pub(super) fn expr(
        &mut self,
        expr: &ast::Expr,
        expected: Option<&Type>,
    ) -> Result<CheckedExpr> {
        self.expr_with_access(expr, expected, false)
    }

    pub(super) fn expr_inner(
        &mut self,
        expr: &ast::Expr,
        context: CallHint<'_>,
        exclusive: bool,
    ) -> Result<CheckedExpr> {
        let expected = context.exact();
        let span = expr.span;
        let (ty, kind) = match &expr.kind {
            E::Scope {
                name,
                options,
                body,
            } => self.scope_block(name.as_deref(), options, body, expected, span)?,
            E::Literal(lit) => {
                let (ty, constant) = literal(lit, expected, false, span)?;
                (ty, C::Literal(constant))
            }
            E::Interpolated(parts) => self.interpolate(parts, span, expected)?,
            E::Group(inner) => {
                let mut resolved = if matches!(context, CallHint::Closure(..)) {
                    self.expr_inner(inner, context, exclusive)?
                } else {
                    self.expr_with_access(inner, expected, exclusive)?
                };
                resolved.span = span;
                return Ok(resolved);
            }
            E::Name(name) if self.find_local(name).is_some() => {
                let id = self.find_local(name).unwrap();
                let local = &self.locals[id.0];
                self.checker
                    .references
                    .borrow_mut()
                    .push(inspect::SourceReference {
                        span,
                        spelling: None,
                        target: inspect::SourceTarget::Local(local.span, local.name.clone()),
                    });
                let mut place =
                    self.visit_places
                        .get(&id)
                        .cloned()
                        .unwrap_or_else(|| CheckedPlace {
                            root: id,
                            projections: Vec::new(),
                            ty: self.locals[id.0].ty.clone(),
                            span,
                        });
                place.span = span;
                (place.ty.clone(), C::Place(place))
            }
            E::Name(name)
                if let Some((index, ty)) = self
                    .env
                    .generics
                    .params
                    .iter()
                    .enumerate()
                    .find_map(|(i, p)| {
                        (p.name == *name)
                            .then_some(p.const_ty.as_ref())
                            .flatten()
                            .map(|ty| (i, ty))
                    }) =>
            {
                (ty.clone(), C::ConstParam(index))
            }
            E::Name(_) | E::Case(_) => return self.named(expr, context),
            E::Closure { .. } if let CallHint::Closure(want, solved) = context => {
                let value = self.partial_closure(expr, want, &mut solved.to_vec())?;
                let Type::Closure(shape) = &value.ty else {
                    unreachable!()
                };
                if !shape.fields.is_empty() {
                    if want.owned && shape.signature.owned {
                        return Ok(value);
                    }
                    return Err(invalid(
                        span,
                        "a native function pointer requires a capture-free closure",
                    ));
                }
                let pointer = closure::pointer_signature(shape.signature.clone(), want, span)?;
                return Ok(self.node(
                    span,
                    pointer,
                    C::FunctionAddress(shape.function, shape.type_args.clone()),
                ));
            }
            E::Closure {
                captures,
                mode,
                parameters,
                result,
                body,
            } => {
                return self.closure(
                    span,
                    captures.as_deref(),
                    *mode,
                    parameters,
                    result.as_ref(),
                    body,
                    expected,
                    None,
                    None,
                );
            }
            E::Field(base, field) => {
                if let E::Name(name) = &base.kind
                    && self.find_local(name).is_none()
                    && self.lookup(base)?.is_none()
                    && let Some(ty) = scalar(name)
                    && let Some((min, max)) = ty.integer_bounds()
                    && matches!(field.as_str(), "min" | "max")
                {
                    self.expect(span, &ty, expected)?;
                    return Ok(self.node(
                        span,
                        ty,
                        C::Literal(Constant::Integer(if field == "min" { min } else { max })),
                    ));
                }
                if field == "drop"
                    && matches!(self.type_head_expr(base)?, Some((Declaration::Trait(id), _)) if id == self.program().builtins.drop_trait)
                {
                    return Err(Diagnostic::invalid(
                        "V1011",
                        "Drop.drop cannot be used as a function value; use drop(take x)",
                    )
                    .at(span));
                }
                if matches!(
                    self.lookup_decl(expr)?,
                    Some(Declaration::Const(_) | Declaration::Function(_) | Declaration::Math(_))
                ) {
                    return self.named(expr, context);
                }
                if self.enum_head_expr(base)?.is_some() {
                    return self.variant_value(expr, expected, None);
                }
                let base = self.expr_with_access(base, None, exclusive)?;
                let base = self.box_payload(base)?;
                if matches!(base.ty, Type::Table(..)) {
                    return self.table_column(base, field, span, expected, exclusive);
                }
                let (field, ty) = match self.field(&base.ty, field, span) {
                    Err(_)
                        if field == "drop"
                            && ownership::may_have_custom_drop(
                                self.program(),
                                &self.env.generics,
                                &base.ty,
                            ) =>
                    {
                        return Err(Diagnostic::invalid(
                            "V1011",
                            "Drop.drop cannot be used as a function value; use drop(take x)",
                        )
                        .at(span));
                    }
                    result => result?,
                };
                return self.project(base, Projection::Field(field), ty, span, expected);
            }
            E::Specialize(base, args)
                if let Some(Declaration::Function(id)) = self.lookup_decl(base)? =>
            {
                return self.specialized_function_value(id, args, context, span);
            }
            E::Specialize(base, _) => {
                if let E::Name(name) = &base.kind
                    && self.find_local(name).is_none()
                    && self.lookup(base)?.is_none()
                {
                    return Err(invalid(base.span, format!("unknown name '{name}'")));
                }
                self.expr(base, None)?;
                return Err(invalid(span, "expected a generic function"));
            }
            E::Index(base, args) => {
                if matches!(self.lookup_decl(base)?, Some(Declaration::Function(_))) {
                    return Err(invalid(span, "function does not support indexing"));
                }
                let base = self.expr_with_access(base, None, exclusive)?;
                let [arg] = args.as_slice() else {
                    return Err(invalid(span, "indexing requires one index"));
                };
                if let Some((ty, index)) = self.gpu_subscript(&base.ty, arg, span)? {
                    return self.project(
                        base,
                        Projection::Index(Box::new(index)),
                        ty,
                        span,
                        expected,
                    );
                }
                let ty = base
                    .ty
                    .element()
                    .cloned()
                    .ok_or_else(|| invalid(span, "type does not support indexing"))?;
                if matches!(
                    arg.kind,
                    E::Range {
                        start: None,
                        end: None,
                        inclusive: false
                    }
                ) {
                    return self.range_projection(base, ty, None, exclusive, span, expected);
                }
                // Infer the operand before choosing element or range access.
                // An int hint here would force e.g. identity(range) to return int.
                let index = self.index_operand(arg, None)?;
                if matches!(self.normalize(&index.ty), Type::Range(elem) if *elem == Type::Int) {
                    return self.range_projection(base, ty, Some(index), exclusive, span, expected);
                }
                let index = self.widen_index(index);
                self.expect(index.span, &index.ty, Some(&Type::Int))?;
                if self.prove_array_index(&base.ty, &index) {
                    self.checker.checked.proven_indexes.insert(index.id);
                }
                return self.project(base, Projection::Index(Box::new(index)), ty, span, expected);
            }
            E::Tuple(items) => {
                if items.is_empty() {
                    (Type::Void, C::Tuple(Vec::new()))
                } else {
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
            }
            E::Array(items) => {
                let length = Type::const_integer(items.len() as i128);
                let hint = self.array_hint(expected, &length, span)?;
                let (elem, items) = self.array_elements(items, hint, span)?;
                (
                    Type::Array {
                        elem: Box::new(elem),
                        len: Box::new(length),
                    },
                    C::Array(items),
                )
            }
            E::Repeat(value, len) => {
                let len = self
                    .checker
                    .const_expression_type(len, &Type::Int, &self.env)?;
                self.checker.check_length(&len, span)?;
                let value = self.value(value, self.array_hint(expected, &len, span)?)?;
                if len.as_const_integer().is_none_or(|n| n > 1) && !self.is_copy(&value.ty) {
                    return Err(invalid(value.span, "repetition requires a Copy element"));
                }
                (
                    Type::Array {
                        elem: Box::new(value.ty.clone()),
                        len: Box::new(len.clone()),
                    },
                    C::Repeat(Box::new(value), Box::new(len)),
                )
            }
            E::Record {
                constructor,
                fields,
            } => return self.record(constructor, fields, expected, span),
            E::Call(callee, args) => {
                return self.call(
                    callee,
                    args,
                    CallHint::Exact(expected),
                    span,
                    None,
                    exclusive,
                );
            }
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
            E::Unary("mut", inner) => return self.exclusive_projection(inner, expected, span),
            E::Unary("take", inner) => {
                let hint = expected.filter(|ty| self.normalize(ty) != Type::Str);
                let e = self.expr(inner, hint)?;
                self.expect(span, &e.ty, expected)?;
                let mut e = self.own(e)?;
                e.span = span;
                return Ok(e);
            }
            E::Unary(op, inner) => {
                let inner = if matches!(*op, "-" | "~") {
                    self.numeric_operand(
                        inner,
                        expected.filter(|ty| !matches!(ty, Type::Index(_))),
                    )?
                } else {
                    self.expr(inner, expected)?
                };
                let ty = self.normalize(&inner.ty);
                let operand = match &ty {
                    Type::Simd(elem, _) => elem,
                    _ => &ty,
                };
                let unary = match *op {
                    "-" if is_number(operand)
                        && operand.integer_bounds().is_none_or(|(lo, _)| lo < 0) =>
                    {
                        UnaryOp::Negate
                    }
                    "~" if operand.integer_bounds().is_some() => UnaryOp::BitNot,
                    "not" if inner.ty == Type::Bool => UnaryOp::Not,
                    "-" | "~" if !is_number(operand) => {
                        let op = if *op == "-" {
                            UnaryOp::Negate
                        } else {
                            UnaryOp::BitNot
                        };
                        let expr = self.operator_call(Operator::Unary(op), ty, [inner], span)?;
                        self.expect(span, &expr.ty, expected)?;
                        return Ok(expr);
                    }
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
                    expected.filter(|ty| !comparison(op) && !matches!(ty, Type::Index(_)))
                };
                let (left, right) = if matches!(op, BinaryOp::And | BinaryOp::Or) {
                    let left = self.expr(left, hint)?;
                    let right = self.expr(right, Some(&left.ty))?;
                    (left, right)
                } else if let Some(expected_simd) =
                    hint.filter(|ty| matches!(self.normalize(ty), Type::Simd(..)))
                {
                    let expected_simd = self.normalize(expected_simd);
                    let Type::Simd(elem, _) = &expected_simd else {
                        unreachable!()
                    };
                    let check_side = |this: &mut Self, side: &ast::Expr| -> Result<CheckedExpr> {
                        if untyped_number(side) {
                            this.numeric_operand(side, Some(elem))
                        } else if super::simd::is_untyped_simd_constructor(side) {
                            this.expr(side, Some(&expected_simd))
                        } else {
                            this.numeric_operand(side, None)
                        }
                    };
                    let mut left = check_side(self, left)?;
                    let mut right = check_side(self, right)?;
                    let lt = self.normalize(&left.ty);
                    let rt = self.normalize(&right.ty);
                    if lt == expected_simd && rt == **elem {
                        right = self.splat_expr(right, expected_simd);
                    } else if rt == expected_simd && lt == **elem {
                        left = self.splat_expr(left, expected_simd);
                    }
                    (left, right)
                } else if hint.is_none() && untyped_number(left) && !untyped_number(right) {
                    let right = self.numeric_operand(right, None)?;
                    let left = if matches!(self.normalize(&right.ty), Type::Simd(..)) {
                        self.simd_broadcast_operand(left, &right.ty)?
                    } else {
                        self.numeric_operand(left, Some(&right.ty))?
                    };
                    (left, right)
                } else {
                    let left = self.numeric_operand(left, hint)?;
                    let lhs_ty = self.normalize(&left.ty);
                    let right = if matches!(lhs_ty, Type::Simd(..)) {
                        self.simd_broadcast_operand(right, &lhs_ty)?
                    } else if self.is_simd_lane(&lhs_ty) && !untyped_number(right) {
                        self.numeric_operand(right, None)?
                    } else {
                        self.numeric_operand(right, Some(&left.ty))?
                    };
                    let (left, right) = if self.is_simd_lane(&lhs_ty)
                        && let Type::Simd(elem, _) = self.normalize(&right.ty)
                        && *elem == lhs_ty
                    {
                        let target = right.ty.clone();
                        (self.splat_expr(left, target), right)
                    } else {
                        (left, right)
                    };
                    (left, right)
                };
                let expr = self.build_binary(op, left, right, span)?;
                self.expect(span, &expr.ty, expected)?;
                return Ok(expr);
            }
            E::Range {
                inclusive,
                start,
                end,
            } => {
                // Resolve the default once for constant, host and device loops.
                let start = match start {
                    Some(expr) => self.integer_operand(expr)?,
                    None => self.node(span, Type::Int, C::Literal(Constant::Integer(0))),
                };
                let end = end
                    .as_ref()
                    .map(|expr| self.integer_operand(expr))
                    .transpose()?
                    .map(Box::new);
                (
                    Type::Range(Box::new(Type::Int)),
                    C::Range {
                        inclusive: *inclusive,
                        start: Some(Box::new(start)),
                        end,
                    },
                )
            }
            E::Propagate(inner) => return self.propagate(inner, CallHint::Exact(expected), span),
            E::Catch { value, handler } => {
                return self.catch(value, handler, CallHint::Exact(expected), span);
            }
            E::Unsafe(b) => self.unsafe_block(b, expected)?,
            E::Comptime(form) => self.comptime(form, context)?,
            E::Block(b) => {
                let pointer = super::join::callable_join(expected);
                let b = self.join_block(b, context, pointer.as_ref().or(expected))?;
                (b.ty.clone(), C::Block(b))
            }
            E::With {
                pattern,
                source,
                body,
            } => {
                let mut source = source.as_ref();
                while let E::Group(inner) = &source.kind {
                    source = inner;
                }
                if let E::Call(callee, args) = &source.kind {
                    let projection = ProjectionUse {
                        required: true,
                        pattern,
                        body,
                        otherwise: None,
                    };
                    let value = self.call(
                        callee,
                        args,
                        CallHint::Exact(None),
                        source.span,
                        Some(projection),
                        false,
                    )?;
                    if matches!(value.kind, C::WithProjection { .. }) {
                        self.expect(span, &value.ty, expected)?;
                        return Ok(value);
                    }
                }
                return Err(invalid(source.span, "with requires an accessor call"));
            }
            E::If {
                condition,
                body,
                otherwise,
            } => {
                let outer = self.scopes.len();
                self.scopes.push(BTreeMap::new());
                let condition = if let Condition::Let(pattern, source) = condition.as_ref() {
                    let mut source = source;
                    while let E::Group(inner) = &source.kind {
                        source = inner;
                    }
                    if let E::Call(callee, args) = &source.kind {
                        let projection = ProjectionUse {
                            required: false,
                            pattern,
                            body,
                            otherwise: otherwise.as_deref(),
                        };
                        let value = self.call(
                            callee,
                            args,
                            CallHint::Exact(None),
                            source.span,
                            Some(projection),
                            false,
                        )?;
                        if matches!(value.kind, C::WithProjection { .. }) {
                            self.scopes.pop();
                            self.expect(span, &Type::Void, expected)?;
                            return Ok(value);
                        }
                        let value = self.acquire_pattern_value(value, true)?;
                        CheckedCondition::Let(
                            self.pattern_for_value(pattern, &value.ty, &value, false)?,
                            value,
                        )
                    } else {
                        self.condition(condition)?
                    }
                } else {
                    self.condition(condition)?
                };
                let (body, otherwise) = self.if_arms(outer, body, otherwise.as_deref(), context)?;
                let ty = self.join(
                    &body.ty,
                    otherwise.as_ref().map_or(&Type::Void, |e| &e.ty),
                    expected,
                    span,
                )?;
                (ty, C::If(Box::new(condition), body, otherwise))
            }
            E::Match { scrutinee, arms } => {
                let scrutinee = self.pattern_value(scrutinee, None, true)?;
                let (ty, checked) = self.match_arms(&scrutinee, arms, context)?;
                self.exhaustive(&scrutinee.ty, &checked, span, "non-exhaustive match")?;
                (ty, C::Match(Box::new(scrutinee), checked))
            }
            E::For { label, head, body } => {
                return self.for_expr(label, head, body, span, context);
            }
            E::Transfer { kind, label, value } => {
                return self.transfer(kind, label.as_deref(), value.as_deref(), span);
            }
            _ => return Err(unsupported(span, "expression")),
        };
        let resolved = self.node(span, ty, kind);
        if matches!(expr.kind, E::Unsafe(_)) {
            self.checker.checked.unsafe_blocks.insert(resolved.id);
        }
        self.coerce_expr(resolved, expected)
    }

    fn for_expr(
        &mut self,
        label: &Option<String>,
        head: &ForHead,
        body: &ast::Block,
        span: Span,
        context: CallHint<'_>,
    ) -> Result<CheckedExpr> {
        let expected = context.exact();
        let id = LoopId(self.next_loop);
        self.next_loop += 1;
        self.scopes.push(BTreeMap::new());
        let mut range = None;
        let mut condition = None;
        let mut cursor = None;
        if let ForHead::In(pattern, source) = head {
            let (source, written) = argument_intent(source);
            let (pattern, intent) = match &pattern.kind {
                P::Access(ast::Intent::Mut, inner) if written.is_none() => {
                    (inner.as_ref(), ParamIntent::Mut)
                }
                P::Access(..) => return Err(invalid(pattern.span, "invalid for binding intent")),
                _ => (pattern, written.unwrap_or(ParamIntent::Read)),
            };
            let source = self.expr_with_access(source, None, intent == ParamIntent::Mut)?;
            if source.ty == Type::Never {
                self.scopes.pop();
                return Ok(source);
            }
            if self.gpu_partition_element(&source.ty).is_some() {
                if intent != ParamIntent::Mut || written.is_some() {
                    return Err(invalid(
                        source.span,
                        "GPU partition requires a mutable iteration binding",
                    ));
                }
                range = Some(source);
            } else if matches!(source.ty, Type::Range(_)) && intent == ParamIntent::Read {
                range = Some(source);
            } else if let Some((item, operation)) =
                self.collection_step(&source.ty, intent, source.span)?
            {
                let value = self.collection_loop(
                    id, label, pattern, intent, &item, operation, source, body, span,
                )?;
                self.scopes.pop();
                self.expect(span, &value.ty, expected)?;
                return Ok(value);
            } else {
                let (step, binding) = self.cursor_condition(pattern, source, written)?;
                condition = Some(step);
                cursor = binding;
            }
        }
        let hint = match (head, context) {
            (ForHead::Repeat, CallHint::Closure(sig, solved)) => {
                BreakHint::Closure(Box::new(sig.clone()), solved.to_vec())
            }
            (ForHead::Repeat, _) => {
                BreakHint::Exact(super::join::callable_join(expected).or_else(|| expected.cloned()))
            }
            _ => BreakHint::Exact(Some(Type::Void)),
        };
        self.loops.push(LoopContext {
            id,
            label: label.clone(),
            expected: hint,
            result: None,
            induction: None,
            index_bounds: BTreeMap::new(),
        });
        let head = match head {
            ForHead::In(..) if condition.is_some() => CheckedLoopHead::Cursor(condition.unwrap()),
            ForHead::Repeat => CheckedLoopHead::Loop,
            ForHead::Condition(condition) => CheckedLoopHead::While(self.condition(condition)?),
            ForHead::In(pattern, _) => {
                let range = range.unwrap();
                let (pattern, elem, mutable) = if let Type::Range(elem) = &range.ty {
                    (pattern, (**elem).clone(), false)
                } else if let Some(elem) = self.gpu_partition_element(&range.ty)
                    && let P::Access(ast::Intent::Mut, inner) = &pattern.kind
                {
                    (inner.as_ref(), elem, true)
                } else {
                    return Err(invalid(
                        range.span,
                        "for requires an integer range or lane partition",
                    ));
                };
                let pattern = self.pattern(pattern, &elem, mutable)?;
                if !self.irrefutable(&pattern) {
                    return Err(invalid(pattern.span, "for pattern must be irrefutable"));
                }
                self.record_range_bound(&pattern, &range);
                CheckedLoopHead::For(pattern, range)
            }
        };
        let body = self.block(body, Some(&Type::Void), true)?;
        self.scopes.pop();
        let context = self.loops.pop().unwrap();
        let ty = context
            .result
            .unwrap_or(if matches!(head, CheckedLoopHead::Loop) {
                Type::Never
            } else {
                Type::Void
            });
        let kind = C::Loop(id, Box::new(head), body);
        let (ty, kind) = if let Some(binding) = cursor {
            let mut block = empty_block(span);
            block.statements.push(binding);
            block.tail = Some(Box::new(self.node(span, ty.clone(), kind)));
            (ty, C::Block(block))
        } else {
            (ty, kind)
        };
        self.finish_expr(span, ty, kind, expected)
    }

    fn operator_call<const N: usize>(
        &mut self,
        op: Operator,
        ty: Type,
        operands: [CheckedExpr; N],
        span: Span,
    ) -> Result<CheckedExpr> {
        let trait_id = self.require_operator(op, &ty, span)?;
        Ok(self.witness_call(trait_id, ty.clone(), ty, operands, span))
    }

    fn witness_call<const N: usize>(
        &mut self,
        trait_id: TraitId,
        receiver_ty: Type,
        result: Type,
        operands: [CheckedExpr; N],
        span: Span,
    ) -> CheckedExpr {
        let args = operands
            .into_iter()
            .enumerate()
            .map(|(parameter, value)| CheckedArgument {
                parameter,
                acquisition: Acquisition::Read,
                value,
            })
            .collect();
        self.node(
            span,
            result,
            C::Call(
                CallTarget::TraitMethod {
                    trait_id,
                    method_index: 0,
                    receiver_ty,
                    trait_args: vec![],
                    fn_args: vec![],
                },
                args,
            ),
        )
    }

    pub(super) fn require_operator(&self, op: Operator, ty: &Type, span: Span) -> Result<TraitId> {
        let trait_id = self
            .program()
            .builtins
            .operator_trait(op)
            .expect("fixed operator");
        if !ty.implements_trait(self.program(), &self.env.generics, &io::trait_ref(trait_id)) {
            return Err(invalid(
                span,
                format!(
                    "operator is not available for this operand type: {} does not implement {}",
                    ty.display_in(self.program(), &self.env.generics),
                    self.program().traits[trait_id.0].name
                ),
            ));
        }
        Ok(trait_id)
    }

    fn build_binary(
        &mut self,
        op: BinaryOp,
        left: CheckedExpr,
        right: CheckedExpr,
        span: Span,
    ) -> Result<CheckedExpr> {
        use BinaryOp::*;
        self.expect(span, &right.ty, Some(&left.ty))?;
        let lhs_ty = self.normalize(&left.ty);
        if lhs_ty == Type::Never || right.ty == Type::Never {
            let ty = if matches!(op, And | Or) && lhs_ty != Type::Never {
                Type::Bool
            } else {
                Type::Never
            };
            return Ok(self.node(span, ty, C::Binary(op, Box::new(left), Box::new(right))));
        }
        if let Type::Simd(_, n) = &lhs_ty
            && comparison(op)
        {
            let mask_ty = self.normalize(&Type::Mask(n.clone()));
            return Ok(self.node(
                span,
                mask_ty,
                C::Call(
                    CallTarget::Builtin(BuiltinOp::Simd(SimdOp::Compare(op))),
                    vec![
                        CheckedArgument {
                            parameter: 0,
                            acquisition: Acquisition::Read,
                            value: left,
                        },
                        CheckedArgument {
                            parameter: 1,
                            acquisition: Acquisition::Read,
                            value: right,
                        },
                    ],
                ),
            ));
        }
        // A sealed Real witness specializes directly to scalar or lane arithmetic.
        if matches!(op, Add | Mul)
            && left.ty.has_generic()
            && left.ty == right.ty
            && left.ty.implements_trait(
                self.program(),
                &self.env.generics,
                &io::trait_ref(self.program().builtins.real_trait),
            )
        {
            return Ok(self.node(
                span,
                left.ty.clone(),
                C::Binary(op, Box::new(left), Box::new(right)),
            ));
        }
        // Primitive comparisons and operators stay as direct BinaryOp.
        let primitive_cmp = self.is_simd_lane(&lhs_ty) || matches!(lhs_ty, Type::Bool | Type::Str);
        if matches!(op, Eq | Ne) && !primitive_cmp {
            if !lhs_ty.is_equal_in(self.program(), &self.env.generics) {
                return Err(invalid(
                    span,
                    format!(
                        "type {} does not implement Equal",
                        lhs_ty.display_in(self.program(), &self.env.generics)
                    ),
                ));
            }
            let eq_call = self.witness_call(
                self.program().builtins.equal_trait,
                lhs_ty,
                Type::Bool,
                [left, right],
                span,
            );
            return Ok(if op == Ne {
                self.node(span, Type::Bool, C::Unary(UnaryOp::Not, Box::new(eq_call)))
            } else {
                eq_call
            });
        }
        if matches!(op, Lt | Le | Gt | Ge) && !primitive_cmp {
            let b = self.program().builtins;
            let total = lhs_ty.is_order_in(self.program(), &self.env.generics);
            if !total
                && !lhs_ty.implements_trait(
                    self.program(),
                    &self.env.generics,
                    &io::trait_ref(b.partial_order_trait),
                )
            {
                return Err(invalid(
                    span,
                    format!(
                        "type {} does not implement PartialOrder",
                        lhs_ty.display_in(self.program(), &self.env.generics)
                    ),
                ));
            }
            let ordering_enum = self.program().builtins.ordering_enum;
            let ordering_ty = Type::Enum(ordering_enum, Vec::new());
            let result = if total {
                ordering_ty.clone()
            } else {
                Type::Option(Box::new(ordering_ty.clone()))
            };
            let witness = if total {
                b.order_trait
            } else {
                b.partial_order_trait
            };
            let cmp_call = self.witness_call(witness, lhs_ty, result.clone(), [left, right], span);
            let (less_val, eq_val, greater_val) = match op {
                Lt => (true, false, false),
                Le => (true, true, false),
                Gt => (false, false, true),
                Ge => (false, true, true),
                _ => unreachable!(),
            };
            let arm = |this: &mut Self, idx: usize, val: bool| CheckedArm {
                pattern: CheckedPattern {
                    ty: result.clone(),
                    span,
                    kind: {
                        let tag = Pat::Variant(VariantId::Enum(ordering_enum, idx), Vec::new());
                        if total {
                            tag
                        } else {
                            Pat::Variant(
                                VariantId::Some,
                                vec![(
                                    0,
                                    CheckedPattern {
                                        ty: ordering_ty.clone(),
                                        span,
                                        kind: tag,
                                    },
                                )],
                            )
                        }
                    },
                },
                guard: None,
                body: this.node(span, Type::Bool, C::Literal(Constant::Bool(val))),
            };
            let mut arms = vec![
                arm(self, 0, less_val),
                arm(self, 1, eq_val),
                arm(self, 2, greater_val),
            ];
            if !total {
                arms.push(CheckedArm {
                    pattern: CheckedPattern {
                        ty: result,
                        span,
                        kind: Pat::Variant(VariantId::None, vec![]),
                    },
                    guard: None,
                    body: self.node(span, Type::Bool, C::Literal(Constant::Bool(false))),
                });
            }
            return Ok(self.node(span, Type::Bool, C::Match(Box::new(cmp_call), arms)));
        }

        if !self.is_simd_lane(&lhs_ty)
            && !matches!(lhs_ty, Type::Simd(..))
            && !matches!(op, And | Or)
            && !comparison(op)
        {
            return self.operator_call(Operator::Binary(op), lhs_ty, [left, right], span);
        }
        let ty = self.binary_types(op, &left.ty, &right.ty, span)?;
        Ok(self.node(span, ty, C::Binary(op, Box::new(left), Box::new(right))))
    }

    fn array_hint<'t>(
        &self,
        expected: Option<&'t Type>,
        len: &Type,
        span: Span,
    ) -> Result<Option<&'t Type>> {
        match expected {
            Some(Type::Array { len: want, .. }) if self.normalize(want) != self.normalize(len) => {
                Err(invalid(
                    span,
                    format!(
                        "expected {} array elements, found {}",
                        want.display_in(self.program(), &self.env.generics),
                        len.display_in(self.program(), &self.env.generics)
                    ),
                ))
            }
            Some(Type::Array { elem, .. }) => Ok(Some(elem)),
            _ => Ok(None),
        }
    }

    pub(super) fn join(
        &self,
        left: &Type,
        right: &Type,
        expected: Option<&Type>,
        span: Span,
    ) -> Result<Type> {
        if *left == Type::Never {
            return Ok(right.clone());
        }
        if let (Type::FnPointer(a), Type::FnPointer(b)) = (left, right) {
            if a.accepts_pointer(b) {
                return Ok(left.clone());
            }
            if b.accepts_pointer(a) {
                return Ok(right.clone());
            }
            if let Some(Type::Callable(want) | Type::FnPointer(want)) = expected
                && want.accepts_pointer(a)
                && want.accepts_pointer(b)
            {
                return Ok(want.clone().into_pointer());
            }
        }
        self.expect(span, right, Some(left))?;
        Ok(left.clone())
    }

    pub(super) fn binary_types(
        &self,
        op: BinaryOp,
        left: &Type,
        right: &Type,
        span: Span,
    ) -> Result<Type> {
        use BinaryOp::*;
        self.expect(span, right, Some(left))?;
        if *left == Type::Never || *right == Type::Never {
            return Ok(if matches!(op, And | Or) && *left != Type::Never {
                Type::Bool
            } else {
                Type::Never
            });
        }
        if (matches!(left, Type::Simd(..)) || (!is_number(left) && self.is_simd_lane(left)))
            && !comparison(op)
            && !matches!(op, And | Or)
        {
            self.require_operator(Operator::Binary(op), left, span)?;
            return Ok(left.clone());
        }
        let valid = match op {
            Eq | Ne | Lt | Le | Gt | Ge => {
                self.is_simd_lane(left) || matches!(left, Type::Bool | Type::Str)
            }
            Add | Sub | Mul | Div => self.is_simd_lane(left),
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

    fn named(&mut self, expr: &ast::Expr, context: CallHint<'_>) -> Result<CheckedExpr> {
        let expected = context.exact();
        match self.lookup_decl(expr)? {
            Some(Declaration::Const(id)) => {
                let (ty, kind) = if let Some(constant) = self.program().consts.get(id.0) {
                    (constant.ty.clone(), C::Const(id))
                } else {
                    let Some(Binding::Declaration(decl)) = self.lookup(expr)? else {
                        unreachable!("unregistered source constant")
                    };
                    let (ty, value) = self.checker.constant(decl)?;
                    (ty, C::Literal(value))
                };
                return self.finish_expr(expr.span, ty, kind, expected);
            }
            Some(Declaration::Function(id)) => {
                self.checker.prepare_const_header(id)?;
                return self.function_value(id, vec![], context, expr.span);
            }
            Some(Declaration::Math(_)) => {
                return Err(unsupported(expr.span, "builtin function values"));
            }
            _ => {}
        }
        if matches!(&expr.kind, E::Case(_) | E::Name(_)) {
            return self.variant_value(expr, expected, None);
        }
        Err(invalid(expr.span, "expected a value"))
    }

    fn specialized_function_value(
        &mut self,
        id: FnId,
        args: &[ast::TypeArgument],
        context: CallHint<'_>,
        span: Span,
    ) -> Result<CheckedExpr> {
        let mut args = self
            .written_generic_args(Declaration::Function(id), args, span)?
            .unwrap();
        let f = &self.program().functions[id.0];
        if args.len() <= f.generics.params.len() {
            for p in &f.generics.params[args.len()..] {
                let Some(default) = &p.default else { break };
                args.push(self.normalize(&default.substitute(&args)));
            }
        }
        self.function_value(id, args, context, span)
    }

    fn function_value(
        &mut self,
        id: FnId,
        args: Vec<Type>,
        context: CallHint<'_>,
        span: Span,
    ) -> Result<CheckedExpr> {
        let expected = context.exact();
        let f = &self.program().functions[id.0];
        if self.checker.reporting_entry == Some(id) {
            return Err(invalid(
                span,
                "an untyped entry point cannot be called as a helper",
            ));
        }
        if self.program().gpu.kernels.contains_key(&id) {
            return Err(invalid(
                span,
                "GPU kernel reference is only valid in Device.submit",
            ));
        }
        if args.len() != f.generics.params.len()
            || f.is_builtin
            || f.params.iter().any(|p| matches!(p.ty, Type::Callable(_)))
        {
            return Err(unsupported(
                span,
                "unspecialized generic, builtin or callback-taking function values",
            ));
        }
        self.check_function_bounds(f, &args, span)?;
        for ty in f.params.iter().map(|p| p.ty.clone()).chain([f.call_type()]) {
            self.program()
                .validate_const_type(&ty.substitute(&args), span)?;
        }
        let mut signature = super::super::ffi::function_signature(f)
            .map_types(|ty| self.normalize(&ty.substitute(&args)));
        // Partial hints constrain effects, but their unsolved types belong to the callee.
        let contract = match context {
            CallHint::Closure(want, _) => Some(want),
            CallHint::Exact(Some(Type::Callable(want) | Type::FnPointer(want))) => {
                Some(want.as_ref())
            }
            _ => None,
        };
        if let Some(want) = contract {
            if want.effects.pure
                && !matches!(
                    self.program().action_bounds.get(&id),
                    Some(ActionBound::Pure)
                )
            {
                return Err(invalid(
                    span,
                    "a pure callback requires a function declared pure",
                ));
            }
            signature.effects.pure = want.effects.pure;
            if !want.effects.covers(&signature.effects) {
                let dependency = if !want.effects.lending.accepts(&signature.effects.lending) {
                    "lending"
                } else if signature.effects.writes.is_empty() {
                    "return backing"
                } else {
                    "writeback"
                };
                let display =
                    |sig| Type::Callable(sig).display_in(self.program(), &self.env.generics);
                return Err(invalid(
                    span,
                    format!(
                        "function value would erase a {dependency} dependency: expected {}, found {}",
                        display(Box::new(want.clone())),
                        display(Box::new(signature)),
                    ),
                ));
            }
            // Formation may widen the published bound. This is not a
            // conversion of a mutable pointer slot.
            signature.effects = want.effects.clone();
        }
        let (ty, kind) = if let Some(Type::Callable(want)) = expected {
            // A function item has no captures to retain. It can supply
            // either a scoped invocation or the entire factory result.
            signature.owned = want.owned;
            (
                Type::Closure(Box::new(ClosureShape {
                    function: id,
                    named_captures: false,
                    type_args: args,
                    signature,
                    fields: vec![],
                })),
                C::Closure(vec![]),
            )
        } else {
            (
                Type::FnPointer(Box::new(signature)),
                C::FunctionAddress(id, args),
            )
        };
        self.expect(span, &ty, expected)?;
        Ok(self.node(span, ty, kind))
    }
}

pub(super) fn untyped_number(expr: &ast::Expr) -> bool {
    match &expr.kind {
        E::Group(expr) | E::Unary("-" | "~", expr) => untyped_number(expr),
        E::Binary(_, a, b) => untyped_number(a) && untyped_number(b),
        E::Literal(Literal::Integer { suffix: None, .. } | Literal::Float { suffix: None, .. }) => {
            true
        }
        _ => false,
    }
}
