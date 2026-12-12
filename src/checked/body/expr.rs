use super::*;
use super::{call::argument_intent, place::is_fallible_traversal};
use crate::syntax::lexer::Literal;

impl Body<'_, '_> {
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
        expected: Option<&Type>,
        exclusive: bool,
    ) -> Result<CheckedExpr> {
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
            E::Interpolated(parts) => self.interpolate(parts, span)?,
            E::Group(inner) => {
                let mut resolved = self.expr_with_access(inner, expected, exclusive)?;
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
            E::Name(_) | E::Case(_) => return self.named(expr, expected),
            E::Closure {
                mode,
                parameters,
                result,
                body,
            } => {
                return self.closure(
                    span,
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
                    return self.named(expr, expected);
                }
                if self.enum_head_expr(base)?.is_some() {
                    return self.construct_variant(expr, Vec::new(), expected);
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
                return self.specialized_function_value(id, args, expected, span);
            }
            E::Index(base, args) => {
                if let Some(Declaration::Function(id)) = self.lookup_decl(base)? {
                    return self.specialized_function_value(
                        id,
                        &Self::expr_generic_args(args),
                        expected,
                        span,
                    );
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
                let index = self.integer_operand(arg)?;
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
                let element = self.array_hint(expected, &length, span)?;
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
                                len: Box::new(length),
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
            E::Call(callee, args) => return self.call(callee, args, expected, span, None),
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
            E::Unary("mut", inner) => return self.exclusive_column(inner, expected, span),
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
                    "-" | "~" if !matches!(ty, Type::Simd(..)) && !is_number(&ty) => {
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
                let mut operand = |source, hint| {
                    if matches!(op, BinaryOp::And | BinaryOp::Or) {
                        self.expr(source, hint)
                    } else {
                        self.numeric_operand(source, hint)
                    }
                };
                let (left, right) =
                    if hint.is_none() && untyped_number(left) && !untyped_number(right) {
                        let right = operand(right, None)?;
                        (operand(left, Some(&right.ty))?, right)
                    } else {
                        let left = operand(left, hint)?;
                        let right = operand(right, Some(&left.ty))?;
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
                let start = start
                    .as_ref()
                    .map(|expr| self.integer_operand(expr))
                    .transpose()?
                    .map(Box::new);
                let end = end
                    .as_ref()
                    .map(|expr| self.integer_operand(expr))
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
            E::Propagate(inner) => return self.propagate(inner, expected, span),
            E::Catch { value, handler } => {
                let value = self.pattern_value(value, None, true)?;
                let Type::Result { ok, err } = self.normalize(&value.ty) else {
                    return Err(invalid(value.span, "catch requires Result"));
                };
                if value.acquisition == Some(Acquisition::MatchRead) && !self.is_copy(&ok) {
                    return Err(Diagnostic::invalid(
                        "V1002",
                        "extracting an affine success payload from a named Result requires take",
                    )
                    .at(value.span));
                }
                let (pattern, guard) = self.arm_head(handler, &err, &value)?;
                let body = self.value(&handler.body, Some(&ok))?;
                self.scopes.pop();
                let handler = CheckedArm {
                    pattern,
                    guard,
                    body,
                    cleanup: Vec::new(),
                };
                if !self.irrefutable(&handler.pattern) {
                    return Err(invalid(
                        handler.pattern.span,
                        "catch pattern must cover every error",
                    ));
                }
                (*ok, C::Catch(Box::new(value), Box::new(handler)))
            }
            E::Unsafe(b) => self.unsafe_block(b, expected)?,
            E::Comptime(form) => self.comptime(form, expected)?,
            E::Block(b) => {
                let b = self.block(b, expected, true)?;
                (b.ty.clone(), C::Block(b))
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
                            pattern,
                            body,
                            otherwise: otherwise.as_deref(),
                        };
                        let value = self.call(callee, args, None, source.span, Some(projection))?;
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
                let block = self.block_statements(body)?;
                let (body, otherwise) = if let Some(other) = otherwise.as_deref()
                    && expected.is_none()
                    && block.ty != Type::Never
                    && let Some(tail) = body.tail.as_deref()
                    && self.needs_join_context(tail)?
                {
                    // Only the context-dependent tail remains. Neither the
                    // block's locals nor if-let bindings are visible in else.
                    let inner = self.scopes.split_off(outer);
                    let other = self.value(other, None)?;
                    self.scopes.extend(inner);
                    let hint = (other.ty != Type::Never).then_some(&other.ty);
                    let body = self.finish_block(block, body, hint, true)?;
                    self.scopes.pop();
                    (body, Some(Box::new(other)))
                } else {
                    let hint = if otherwise.is_some() {
                        expected
                    } else {
                        Some(&Type::Void)
                    };
                    let body = self.finish_block(block, body, hint, true)?;
                    self.scopes.pop();
                    let fallback =
                        expected.or_else(|| (body.ty != Type::Never).then_some(&body.ty));
                    let otherwise = otherwise
                        .as_ref()
                        .map(|expr| self.value(expr, fallback))
                        .transpose()?
                        .map(Box::new);
                    (body, otherwise)
                };
                let ty = self.join(
                    &body.ty,
                    otherwise.as_ref().map_or(&Type::Void, |e| &e.ty),
                    span,
                )?;
                (ty, C::If(Box::new(condition), body, otherwise, Vec::new()))
            }
            E::Match { scrutinee, arms } => {
                let scrutinee = self.pattern_value(scrutinee, None, true)?;
                let (ty, checked) = self.match_arms(&scrutinee, arms, expected)?;
                self.exhaustive(&scrutinee.ty, &checked, span)?;
                (ty, C::Match(Box::new(scrutinee), checked))
            }
            E::Loop { label, head, body } => {
                let id = LoopId(self.next_loop);
                self.next_loop += 1;
                let range = if let LoopHead::For(pattern, source) = head.as_ref() {
                    let (source, written) = argument_intent(source);
                    let (pattern, mutable) = match &pattern.kind {
                        P::Access(ast::Intent::Mut, inner) => (inner.as_ref(), true),
                        P::Access(..) => {
                            return Err(invalid(pattern.span, "invalid for binding intent"));
                        }
                        _ => (pattern, false),
                    };
                    let source = self.expr(source, None)?;
                    if source.ty == Type::Never {
                        return Ok(source);
                    }
                    if self.gpu_partition_element(&source.ty).is_some() {
                        if !mutable || written.is_some() {
                            return Err(invalid(
                                source.span,
                                "GPU partition requires a mutable iteration binding",
                            ));
                        }
                    } else if !matches!(source.ty, Type::Range(_)) || mutable || written.is_some() {
                        let value = self
                            .traversal(id, label, pattern, mutable, written, source, body, span)?;
                        if expected == Some(&Type::Void) && is_fallible_traversal(&value) {
                            return Err(invalid(span, "fallible traversal result must be used"));
                        }
                        self.expect(span, &value.ty, expected)?;
                        return Ok(value);
                    }
                    Some(source)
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
                    induction: None,
                    induction_bound: None,
                });
                self.scopes.push(BTreeMap::new());
                let head = match head.as_ref() {
                    LoopHead::Loop => CheckedLoopHead::Loop,
                    LoopHead::While(condition) => {
                        CheckedLoopHead::While(self.condition(condition)?)
                    }
                    LoopHead::For(pattern, _) => {
                        let range = range.unwrap();
                        let (pattern, elem, mutable) = if let Type::Range(elem) = &range.ty {
                            if matches!(range.kind, C::Range { start: None, .. }) {
                                return Err(invalid(range.span, "for range requires a start"));
                            }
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
                        let bound = self.range_index_bound(&pattern, &range);
                        self.loops.last_mut().unwrap().induction_bound = bound;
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
        let resolved = self.node(span, ty, kind);
        if matches!(expr.kind, E::Unsafe(_)) {
            self.checker.checked.unsafe_blocks.insert(resolved.id);
        }
        self.coerce_expr(resolved, expected)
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
        // Primitive comparisons and operators stay as direct BinaryOp.
        let primitive_cmp = is_number(&lhs_ty) || matches!(lhs_ty, Type::Bool | Type::Str);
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
                cleanup: Vec::new(),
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
                    cleanup: vec![],
                });
            }
            return Ok(self.node(span, Type::Bool, C::Match(Box::new(cmp_call), arms)));
        }

        if !is_number(&lhs_ty)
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

    fn match_arms(
        &mut self,
        scrutinee: &CheckedExpr,
        arms: &[ast::Arm],
        expected: Option<&Type>,
    ) -> Result<(Type, Vec<CheckedArm>)> {
        enum ArmValue<'a> {
            Checked(CheckedExpr),
            Tail(&'a ast::Expr),
            Block(&'a ast::Block, CheckedBlock, BTreeMap<String, LocalId>),
        }
        let mut ty = Type::Never;
        let mut pending = Vec::with_capacity(arms.len());
        // Bind patterns and check guards and statements in source order. A
        // leading case or literal can wait for a later arm to fix the type.
        for arm in arms {
            let (pattern, guard) = self.arm_head(arm, &scrutinee.ty, scrutinee)?;
            let hint = expected.or_else(|| (ty != Type::Never).then_some(&ty));
            let value = if hint.is_none()
                && let E::Block(source) = &arm.body.kind
            {
                let block = self.block_statements(source)?;
                if block.ty != Type::Never
                    && let Some(tail) = source.tail.as_deref()
                    && self.needs_join_context(tail)?
                {
                    ArmValue::Block(source, block, self.scopes.pop().unwrap())
                } else {
                    ArmValue::Checked(self.arm_block(block, source, None)?)
                }
            } else if hint.is_none() && self.needs_join_context(&arm.body)? {
                ArmValue::Tail(&arm.body)
            } else {
                ArmValue::Checked(self.value(&arm.body, hint)?)
            };
            if let ArmValue::Checked(body) = &value {
                ty = self.join(&ty, &body.ty, body.span)?;
            }
            self.scopes.pop();
            pending.push((pattern, guard, value));
        }
        let mut checked = Vec::with_capacity(arms.len());
        for (pattern, guard, value) in pending {
            let hint = (ty != Type::Never).then_some(&ty);
            let body = match value {
                ArmValue::Checked(body) => body,
                ArmValue::Tail(expr) => self.value(expr, hint)?,
                ArmValue::Block(source, block, locals) => {
                    self.scopes.push(locals);
                    self.arm_block(block, source, hint)?
                }
            };
            if ty == Type::Never {
                ty = body.ty.clone();
            }
            checked.push(CheckedArm {
                pattern,
                guard,
                body,
                cleanup: Vec::new(),
            });
        }
        Ok((ty, checked))
    }

    fn arm_block(
        &mut self,
        block: CheckedBlock,
        source: &ast::Block,
        hint: Option<&Type>,
    ) -> Result<CheckedExpr> {
        let block = self.finish_block(block, source, hint, true)?;
        let value = self.node(source.span, block.ty.clone(), C::Block(block));
        self.own(value)
    }

    // Only defer expressions with no bindings, acquisitions, or effects.
    // In particular a local named like a case is evidence, not a hole.
    fn needs_join_context(&self, expr: &ast::Expr) -> Result<bool> {
        match &expr.kind {
            E::Group(inner) => self.needs_join_context(inner),
            E::Block(block) if block.statements.is_empty() => match block.tail.as_deref() {
                Some(tail) => self.needs_join_context(tail),
                None => Ok(false),
            },
            E::Case(_) => Ok(true),
            E::Name(name) => Ok(self.find_local(name).is_none() && self.lookup(expr)?.is_none()),
            _ => Ok(untyped_number(expr)),
        }
    }

    pub(super) fn join(&self, left: &Type, right: &Type, span: Span) -> Result<Type> {
        if *left == Type::Never {
            return Ok(right.clone());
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
        let lane = match left {
            Type::Simd(elem, _) => Some(elem.as_ref()),
            _ => None,
        };
        let valid = match op {
            Eq | Ne | Lt | Le | Gt | Ge => {
                is_number(left) || matches!(left, Type::Bool | Type::Str)
            }
            Add | Sub | Mul | Div => lane.is_some() || is_number(left),
            Rem | Shl | Shr | BitAnd | BitOr | BitXor => {
                lane.unwrap_or(left).integer_bounds().is_some()
            }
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

    fn named(&mut self, expr: &ast::Expr, expected: Option<&Type>) -> Result<CheckedExpr> {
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
                return self.function_value(id, vec![], expected, expr.span);
            }
            Some(Declaration::Math(_)) => {
                return Err(unsupported(expr.span, "builtin function values"));
            }
            _ => {}
        }
        if matches!(&expr.kind, E::Case(_) | E::Name(_)) {
            return self.construct_variant(expr, Vec::new(), expected);
        }
        Err(invalid(expr.span, "expected a value"))
    }

    fn specialized_function_value(
        &mut self,
        id: FnId,
        args: &[ast::TypeArgument],
        expected: Option<&Type>,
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
        self.function_value(id, args, expected, span)
    }

    fn function_value(
        &mut self,
        id: FnId,
        args: Vec<Type>,
        expected: Option<&Type>,
        span: Span,
    ) -> Result<CheckedExpr> {
        let f = &self.program().functions[id.0];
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
        if let Some(Type::Callable(want) | Type::FnPointer(want)) = expected {
            if !want.effects.covers(&signature.effects) {
                return Err(invalid(
                    span,
                    if signature.effects.writes.is_empty() {
                        "function value would erase a return backing dependency"
                    } else {
                        "function value would erase a writeback dependency"
                    },
                ));
            }
            // Formation may widen the published bound. This is not a
            // conversion of a mutable pointer slot.
            signature.effects = want.effects.clone();
        }
        let (ty, kind) = if matches!(expected, Some(Type::Callable(_))) {
            (
                Type::Closure(Box::new(ClosureShape {
                    function: id,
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
        E::Group(expr) | E::Unary("-", expr) => untyped_number(expr),
        E::Literal(Literal::Integer { suffix: None, .. } | Literal::Float { suffix: None, .. }) => {
            true
        }
        _ => false,
    }
}
