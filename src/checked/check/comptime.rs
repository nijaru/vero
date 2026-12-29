//! Check the two compile-time control constructs against their generic context.

use super::construct::expr_to_ast_type;
use super::*;
use crate::syntax::lexer::Literal;

impl Body<'_, '_> {
    pub(super) fn comptime(
        &mut self,
        form: &ast::Expr,
        context: super::call::CallHint<'_>,
    ) -> Result<(Type, CheckedExprKind)> {
        let expected = context.exact();
        match &form.kind {
            E::If {
                condition,
                body,
                otherwise,
            } => {
                let Condition::Value(condition) = condition.as_ref() else {
                    return Err(invalid(
                        form.span,
                        "comptime if requires a constant predicate",
                    ));
                };
                let predicate = self.comptime_predicate(condition)?;
                let pointer = otherwise
                    .as_ref()
                    .and_then(|_| super::join::callable_join(expected));
                let expected = pointer.as_ref().or(expected);
                let then_hint = if otherwise.is_some() {
                    expected
                } else {
                    Some(&Type::Void)
                };
                let then = self.comptime_arm(&predicate, true, |this| {
                    this.join_block(body, context, then_hint)
                })?;
                let otherwise = otherwise
                    .as_deref()
                    .map(|expr| {
                        let else_hint =
                            expected.or_else(|| super::join::sibling_hint(&then.ty, expr));
                        self.comptime_arm(&predicate, false, |this| {
                            this.join_value(expr, context, else_hint)
                        })
                        .map(Box::new)
                    })
                    .transpose()?;
                let ty = self.join(
                    &then.ty,
                    otherwise.as_ref().map_or(&Type::Void, |expr| &expr.ty),
                    expected,
                    form.span,
                )?;
                Ok((
                    ty,
                    C::If(
                        Box::new(CheckedCondition::Comptime(predicate)),
                        then,
                        otherwise,
                    ),
                ))
            }
            E::For { label, head, body } => {
                let ForHead::In(pattern, range) = head.as_ref() else {
                    return Err(invalid(
                        form.span,
                        "comptime for requires a half-open range L..N",
                    ));
                };
                self.comptime_for(form.span, label, pattern, range, body)
            }
            _ => Err(invalid(form.span, "comptime requires if or for")),
        }
    }

    fn comptime_arm<T>(
        &mut self,
        predicate: &ComptimePredicate,
        positive: bool,
        check: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        let mut outer = self.env.generics.clone();
        match predicate {
            ComptimePredicate::Capability(ty, witness) if positive => {
                self.env.generics.assume_trait(ty, witness)
            }
            ComptimePredicate::Scalar(pred) => {
                refine(
                    &self.checker.checked,
                    &mut self.env.generics,
                    pred,
                    positive,
                );
            }
            _ => return check(self),
        }
        let result = check(self);
        // Keep lexical visit witnesses for ownership, but discard arm evidence.
        outer
            .params
            .extend_from_slice(&self.env.generics.params[outer.params.len()..]);
        self.env.generics = outer;
        result
    }

    fn comptime_predicate(&mut self, expr: &ast::Expr) -> Result<ComptimePredicate> {
        let expr = ungroup(expr);
        if let E::Binary(op, left, right) = &expr.kind {
            if *op == "implements" {
                let queried = expr_to_ast_type(left)?;
                let target = expr_to_ast_type(right)?;
                let ty = self.ty(&queried)?;
                let witness = self.checker.resolve_trait_ref(&target, &mut self.env)?;
                return Ok(ComptimePredicate::Capability(ty, witness));
            }
            if let E::Field(base, field) = &ungroup(left).kind
                && matches!(&base.kind, E::Name(name) if name == "target" && self.find_local(name).is_none())
            {
                if *op != "==" {
                    return Err(invalid(
                        expr.span,
                        "comptime target queries require equality",
                    ));
                }
                return target_query(field, right).map(ComptimePredicate::Target);
            }
        }
        let predicate = self.expr(expr, Some(&Type::Bool))?;
        self.require_comptime_scalar(&predicate)?;
        Ok(ComptimePredicate::Scalar(Box::new(predicate)))
    }

    fn comptime_for(
        &mut self,
        span: Span,
        label: &Option<String>,
        pattern: &ast::Pattern,
        range: &ast::Expr,
        body: &ast::Block,
    ) -> Result<(Type, CheckedExprKind)> {
        let range = self.expr(range, None)?;
        let parameter = range.place().map(|p| self.locals[p.root.0].span);
        let pack = parameter.is_some_and(|span| {
            matches!(
                self.program().parameter_binder(span),
                Some(ParameterBinder::Pack { .. })
            )
        });
        let element = if pack {
            self.record_pack_use(&range)?;
            let span = parameter.unwrap();
            let Some(ParameterBinder::Pack { slot, witness_end }) = self
                .checker
                .checked
                .parameter_binders
                .get_mut(&(span.file, span.start))
            else {
                unreachable!()
            };
            // Separate visits have independent element types, including when
            // nested. Reusing the pack binder would falsely equate x and y.
            let index = self.env.generics.params.len();
            self.env
                .generics
                .params
                .push(self.env.generics.params[*slot].clone());
            *witness_end = index + 1;
            Type::Param(index)
        } else if let C::Range {
            inclusive: false,
            start: Some(start),
            end: Some(end),
        } = &range.kind
        {
            self.require_comptime_scalar(start)?;
            self.require_comptime_scalar(end)?;
            Type::Int
        } else {
            return Err(invalid(
                range.span,
                "comptime for requires a half-open range L..N or a pack parameter",
            ));
        };
        self.scopes.push(BTreeMap::new());
        let pattern = self.pattern(pattern, &element, false)?;
        let induction = match pattern.kind {
            Pat::Bind(local) if pack => {
                self.locals[local.0].borrowed = true;
                None
            }
            Pat::Bind(local) => Some(local),
            Pat::Wildcard => None,
            _ => {
                return Err(invalid(
                    pattern.span,
                    "comptime for requires an induction binding",
                ));
            }
        };
        let id = LoopId(self.next_loop);
        self.next_loop += 1;
        self.loops.push(LoopContext {
            id,
            label: label.clone(),
            expected: BreakHint::Exact(Some(Type::Void)),
            result: None,
            induction,
            index_bounds: BTreeMap::new(),
        });
        self.record_range_bound(&pattern, &range);
        let first_local = self.locals.len();
        let checked = self.block(body, Some(&Type::Void), true)?;
        if pack {
            self.checker
                .checked
                .pack_visits
                .insert(range.id, first_local..self.locals.len());
        }
        self.loops.pop();
        self.scopes.pop();
        self.expect(span, &checked.ty, Some(&Type::Void))?;
        Ok((
            Type::Void,
            C::Loop(
                id,
                Box::new(CheckedLoopHead::ComptimeFor(pattern, range)),
                checked,
            ),
        ))
    }

    pub(super) fn record_range_bound(&mut self, pattern: &CheckedPattern, range: &CheckedExpr) {
        if let Pat::Bind(local) = pattern.kind
            && !self.locals[local.0].mutable
            && pattern.ty == Type::Int
            && let C::Range {
                inclusive: false,
                start: Some(start),
                end: Some(end),
            } = &range.kind
            && start.ty == Type::Int
            && end.ty == Type::Int
            && let C::Literal(Constant::Integer(lower)) = start.kind
            && lower >= 0
            && let Some(upper) = self.index_bound(end)
        {
            self.loops
                .last_mut()
                .unwrap()
                .index_bounds
                .insert(local, IndexBounds { lower, upper });
        }
    }

    pub(super) fn record_index_binding(&mut self, pattern: &CheckedPattern, value: &CheckedExpr) {
        if !self.loops.is_empty()
            && let Pat::Bind(local) = pattern.kind
            && !self.locals[local.0].mutable
            && pattern.ty == Type::Int
            && let Some(bounds) = self.index_bounds(value)
        {
            self.loops
                .last_mut()
                .unwrap()
                .index_bounds
                .insert(local, bounds);
        }
    }

    // Subtraction preserves the exclusive upper bound. Reduce the lower bound
    // too, so a chain of immutable aliases cannot spend the same offset twice.
    fn index_bounds(&self, expr: &CheckedExpr) -> Option<IndexBounds> {
        if expr.ty != Type::Int {
            return None;
        }
        match &expr.kind {
            C::Place(place) if place.projections.is_empty() => self
                .loops
                .iter()
                .rev()
                .find_map(|context| context.index_bounds.get(&place.root).cloned()),
            C::Binary(BinaryOp::Sub, left, right) => {
                let C::Literal(Constant::Integer(offset)) = right.kind else {
                    return None;
                };
                let mut bounds = self.index_bounds(left)?;
                if right.ty != Type::Int || !(0..=bounds.lower).contains(&offset) {
                    return None;
                }
                bounds.lower -= offset;
                Some(bounds)
            }
            _ => None,
        }
    }

    fn index_bound(&self, end: &CheckedExpr) -> Option<Type> {
        // Array length is fixed by its checked type, even if obtaining a
        // reference to the array is a runtime operation.
        if let C::Call(CallTarget::Builtin(BuiltinOp::Len), args) = &end.kind
            && let Type::Array { len, .. } = self.normalize(&args[0].value.ty)
        {
            return Some(*len);
        }
        super::super::constant::expression_term(self.program(), end)
            .ok()
            .map(|term| Type::Const(Box::new(term)))
    }

    pub(super) fn prove_array_index(&self, array: &Type, index: &CheckedExpr) -> bool {
        let Type::Array { len, .. } = self.normalize(array) else {
            return false;
        };
        let bound = match &index.kind {
            C::Literal(Constant::Integer(n)) => {
                return len
                    .as_const_integer()
                    .is_some_and(|len| (0..len).contains(n));
            }
            C::Place(_) | C::Binary(..) => self.index_bounds(index).map(|bounds| bounds.upper),
            C::Call(CallTarget::Builtin(BuiltinOp::IndexWiden), args) => {
                match self.normalize(&args[0].value.ty) {
                    Type::Index(bound) => Some(*bound),
                    _ => unreachable!("checked Index widening"),
                }
            }
            _ => None,
        };
        bound.is_some_and(|bound| {
            bound == *len
                || bound
                    .as_const_integer()
                    .zip(len.as_const_integer())
                    .is_some_and(|(bound, len)| bound <= len)
        })
    }

    fn require_comptime_scalar(&self, expr: &CheckedExpr) -> Result<()> {
        match &expr.kind {
            C::Literal(_) | C::Const(_) | C::ConstParam(_) | C::ConstValue(_) => Ok(()),
            C::Place(place)
                if place.projections.is_empty()
                    && self
                        .loops
                        .iter()
                        .any(|context| context.induction == Some(place.root)) =>
            {
                Ok(())
            }
            C::Unary(_, operand) => self.require_comptime_scalar(operand),
            C::Binary(_, left, right) => {
                self.require_comptime_scalar(left)?;
                self.require_comptime_scalar(right)
            }
            C::Block(block)
                if block.statements.is_empty()
                    && let Some(tail) = &block.tail =>
            {
                self.require_comptime_scalar(tail)
            }
            C::If(condition, yes, Some(no))
                if yes.statements.is_empty()
                    && let CheckedCondition::Value(condition) = condition.as_ref()
                    && let Some(yes) = &yes.tail =>
            {
                self.require_comptime_scalar(condition)?;
                self.require_comptime_scalar(yes)?;
                self.require_comptime_scalar(no)
            }
            C::Catch(..) if super::super::const_eval::exact_trap_operand(expr).is_some() => self
                .require_comptime_scalar(
                    super::super::const_eval::exact_trap_operand(expr).unwrap(),
                ),
            C::Call(
                CallTarget::Builtin(
                    BuiltinOp::IndexWiden
                    | BuiltinOp::Min
                    | BuiltinOp::Max
                    | BuiltinOp::Simd(SimdOp::Widen | SimdOp::RoundTo),
                ),
                args,
            ) if !matches!(expr.ty, Type::Simd(..)) => args
                .iter()
                .try_for_each(|arg| self.require_comptime_scalar(&arg.value)),
            C::Call(CallTarget::Function(id, _), args)
                if self.program().const_functions.contains(id) =>
            {
                for arg in args {
                    self.require_comptime_scalar(&arg.value)?;
                }
                Ok(())
            }
            _ => Err(invalid(
                expr.span,
                "expected a compile-time scalar expression",
            )),
        }
    }
}

fn refine(program: &CheckedProgram, env: &mut GenericParams, pred: &CheckedExpr, positive: bool) {
    use super::super::constant::expression_term;
    use BinaryOp::*;
    use CheckedExprKind::{Binary, Unary};
    let (op, a, b) = match &pred.kind {
        Unary(UnaryOp::Not, inner) => return refine(program, env, inner, !positive),
        Binary(op @ (And | Or), a, b) if (*op == And) == positive => {
            refine(program, env, a, positive);
            return refine(program, env, b, positive);
        }
        Binary(op, a, b) => (*op, a, b),
        _ => return,
    };
    let operand = |expr: &CheckedExpr| {
        let term = Type::Const(Box::new(expression_term(program, expr).ok()?));
        let term = if term.has_generic() {
            term
        } else {
            program.eval_const_type(&term, expr.span).ok()?
        };
        let Type::Const(term) = term else { return None };
        Some(*term)
    };
    let (Some(a), Some(b)) = (operand(a), operand(b)) else {
        return;
    };
    let (Some(left), Some(right)) = (
        a.integer_interval(program, env),
        b.integer_interval(program, env),
    ) else {
        return;
    };
    // Both sides may be singletons from earlier conjuncts. Refine each
    // against the original intervals so a contradiction invalidates both.
    let reversed = match op {
        Lt => Gt,
        Le => Ge,
        Gt => Lt,
        Ge => Le,
        _ => op,
    };
    for (expr, (lo, hi), (n, end), op) in [(a, left, right, op), (b, right, left, reversed)] {
        if n != end
            || expr
                .integer_interval(program, &GenericParams::default())
                .is_some_and(|(l, h)| l == h)
        {
            continue;
        }
        // Vero integers have at most 64 bits; strict endpoints fit in i128.
        let bounds = match (op, positive) {
            (Eq, true) | (Ne, false) => (n, n),
            (Ne, true) | (Eq, false) => {
                env.const_ne.push((expr, n));
                continue;
            }
            (Ge, true) | (Lt, false) => (n, hi),
            (Gt, true) | (Le, false) => (n + 1, hi),
            (Le, true) | (Gt, false) => (lo, n),
            (Lt, true) | (Ge, false) => (lo, n - 1),
            _ => return,
        };
        env.const_bounds.push((expr, bounds.0, bounds.1));
    }
}

fn ungroup(mut expr: &ast::Expr) -> &ast::Expr {
    while let E::Group(inner) = &expr.kind {
        expr = inner;
    }
    expr
}

fn target_query(field: &str, right: &ast::Expr) -> Result<bool> {
    let host = crate::pkg::Target::host();
    let (current, cases): (&str, &[&str]) = match field {
        "os" => (
            host.os,
            &["linux", "macos", "windows", "freebsd", "wasi", "none"],
        ),
        "arch" => (host.arch, &["x86_64", "aarch64", "wasm32", "riscv64"]),
        // The only execution space admitted by this compilation route is Host.
        "space" => ("host", &["host", "device", "workgroup", "local"]),
        _ => {
            return Err(invalid(
                right.span,
                format!("unknown target property {field}"),
            ));
        }
    };
    let expected = match &ungroup(right).kind {
        E::Case(name) | E::Literal(Literal::Text(name)) => name,
        _ => {
            return Err(invalid(
                right.span,
                format!("expected a target {field} value"),
            ));
        }
    };
    if !cases.iter().any(|case| case.eq_ignore_ascii_case(expected)) {
        return Err(invalid(
            right.span,
            format!("unknown target {field} value {expected}"),
        ));
    }
    Ok(current.eq_ignore_ascii_case(expected))
}
