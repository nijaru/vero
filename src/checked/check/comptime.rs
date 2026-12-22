//! Check the two compile-time control constructs against their generic context.

use super::construct::expr_to_ast_type;
use super::*;
use crate::syntax::lexer::Literal;

impl Body<'_, '_> {
    pub(super) fn comptime(
        &mut self,
        form: &ast::Expr,
        expected: Option<&Type>,
    ) -> Result<(Type, CheckedExprKind)> {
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
                let then_hint = if otherwise.is_some() {
                    expected
                } else {
                    Some(&Type::Void)
                };
                let then = if let ComptimePredicate::Capability(ty, witness) = &predicate {
                    // This evidence is local to the true arm. In particular, it
                    // must not become a constraint on calls of the generic.
                    let mut outer = self.env.generics.clone();
                    self.env.generics.assume_trait(ty, witness);
                    let checked = self.block(body, then_hint, true);
                    // Visit witnesses are lexical types needed by ownership
                    // even after the branch's temporary evidence is gone.
                    outer
                        .params
                        .extend_from_slice(&self.env.generics.params[outer.params.len()..]);
                    self.env.generics = outer;
                    checked?
                } else {
                    self.block(body, then_hint, true)?
                };
                let else_hint = expected.or_else(|| (then.ty != Type::Never).then_some(&then.ty));
                let otherwise = otherwise
                    .as_deref()
                    .map(|expr| self.value(expr, else_hint).map(Box::new))
                    .transpose()?;
                let ty = self.join(
                    &then.ty,
                    otherwise.as_ref().map_or(&Type::Void, |expr| &expr.ty),
                    form.span,
                )?;
                Ok((
                    ty,
                    C::If(
                        Box::new(CheckedCondition::Comptime(predicate)),
                        then,
                        otherwise,
                        Vec::new(),
                    ),
                ))
            }
            E::Loop { label, head, body } => {
                let LoopHead::For(pattern, range) = head.as_ref() else {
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
            breaks: false,
            result: Some(Type::Void),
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
                Vec::new(),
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
            C::If(condition, yes, Some(no), _)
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
