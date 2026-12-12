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
                    let outer = self.env.generics.clone();
                    self.env.generics.assume_trait(ty, witness);
                    let checked = self.block(body, then_hint, true);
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
                        "comptime for requires a range of the form 0..N",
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
        let E::Range {
            inclusive: false,
            start,
            end: Some(end),
        } = &ungroup(range).kind
        else {
            return Err(invalid(
                range.span,
                "comptime for requires a range of the form 0..N",
            ));
        };
        if let Some(start) = start
            && !matches!(
                self.expr(start, Some(&Type::Int))?.kind,
                C::Literal(Constant::Integer(0))
            )
        {
            return Err(invalid(start.span, "comptime for must start at zero"));
        }
        let end = self.integer_operand(end)?;
        self.require_comptime_scalar(&end)?;
        self.scopes.push(BTreeMap::new());
        let pattern = self.pattern(pattern, &Type::Int, false)?;
        let induction = match pattern.kind {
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
        let induction_bound = induction.zip(self.index_bound(&end));
        self.loops.push(LoopContext {
            id,
            label: label.clone(),
            breaks: false,
            result: Some(Type::Void),
            induction,
            induction_bound,
        });
        let checked = self.block(body, Some(&Type::Void), true)?;
        self.loops.pop();
        self.scopes.pop();
        self.expect(span, &checked.ty, Some(&Type::Void))?;
        Ok((
            Type::Void,
            C::Loop(
                id,
                Box::new(CheckedLoopHead::ComptimeFor(pattern, end)),
                checked,
                Vec::new(),
            ),
        ))
    }

    pub(super) fn range_index_bound(
        &self,
        pattern: &CheckedPattern,
        range: &CheckedExpr,
    ) -> Option<(LocalId, Type)> {
        let Pat::Bind(local) = pattern.kind else {
            return None;
        };
        let C::Range {
            inclusive: false,
            start: Some(start),
            end: Some(end),
        } = &range.kind
        else {
            return None;
        };
        if !matches!(start.kind, C::Literal(Constant::Integer(0))) {
            return None;
        }
        self.index_bound(end).map(|bound| (local, bound))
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
            C::Place(place) if place.projections.is_empty() => self
                .loops
                .iter()
                .filter_map(|context| context.induction_bound.as_ref())
                .find_map(|(local, bound)| (*local == place.root).then(|| bound.clone())),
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
            C::Call(
                CallTarget::Builtin(
                    BuiltinOp::IndexWiden
                    | BuiltinOp::Min
                    | BuiltinOp::Max
                    | BuiltinOp::Convert {
                        fallible: false, ..
                    },
                ),
                args,
            ) => args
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
