use super::call::CallHint;
use super::*;

impl Body<'_, '_> {
    pub(super) fn reportable(&self, ty: &Type) -> bool {
        ty.implements_trait(
            self.program(),
            &self.env.generics,
            &TraitRef {
                trait_id: self.program().builtins.diagnostic_trait,
                args: vec![],
            },
        )
    }

    pub(super) fn report_arguments(
        &mut self,
        args: &[ast::Argument],
        span: Span,
    ) -> Result<(Type, C)> {
        let indices = super::call::intrinsic_indices(args, &["problem", "context"])?;
        if !indices.contains(&0) || args.len() > 2 {
            return Err(invalid(
                span,
                "report requires a problem and optional context",
            ));
        }
        let mut checked = Vec::new();
        for (arg, index) in args.iter().zip(indices) {
            if matches!(arg.value.kind, E::Spread(_)) {
                return Err(invalid(
                    arg.value.span,
                    "report takes one problem, not a pack",
                ));
            }
            let arg = self.argument(
                &arg.value,
                index,
                ParamIntent::Read,
                (index == 1).then_some(&Type::Str),
            )?;
            if index == 0 && !self.reportable(&arg.value.ty) {
                return Err(invalid(
                    arg.value.span,
                    format!(
                        "cannot report {}; reporting requires Diagnostic",
                        arg.value.ty.display_in(self.program(), &self.env.generics)
                    ),
                ));
            }
            checked.push(arg);
        }
        Ok((
            Type::Void,
            C::Call(CallTarget::Builtin(BuiltinOp::Report), checked),
        ))
    }

    // Pass the success context through extraction, without inventing an
    // expected error type or coercing the wrapper itself.
    pub(super) fn result_operand(
        &mut self,
        inner: &ast::Expr,
        context: CallHint<'_>,
    ) -> Result<CheckedExpr> {
        let hint = match context {
            CallHint::Exact(Some(ty)) => CallHint::Success(ty),
            CallHint::Boxed(..) => context,
            _ => return self.expr(inner, None),
        };
        match &inner.kind {
            E::Group(expr) => {
                let mut value = self.result_operand(expr, context)?;
                value.span = inner.span;
                Ok(value)
            }
            E::Call(callee, args) => self.call(callee, args, hint, inner.span, None, false),
            E::With { .. } => self.expr_inner(inner, hint, false),
            _ => self.expr(inner, None),
        }
    }

    pub(super) fn propagate(
        &mut self,
        inner: &ast::Expr,
        context: CallHint<'_>,
        span: Span,
    ) -> Result<CheckedExpr> {
        self.ensure_transfer(span)?;
        let mut operand = inner;
        while let E::Group(expr) = &operand.kind {
            operand = expr;
        }
        let previous = self.propagated_call.replace(operand.span);
        let value = self.result_operand(inner, context);
        self.propagated_call = previous;
        let value = value?;
        let value = self.acquire_sum_value(value)?;
        self.propagate_value(value, context.exact(), span)
    }

    pub(super) fn catch(
        &mut self,
        value: &ast::Expr,
        handler: &ast::Arm,
        context: CallHint<'_>,
        span: Span,
    ) -> Result<CheckedExpr> {
        let value = self.result_operand(value, context)?;
        let value = self.acquire_pattern_value(value, true)?;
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
        };
        self.exhaustive(
            &err,
            std::slice::from_ref(&handler),
            handler.pattern.span,
            "non-exhaustive catch",
        )?;
        self.finish_expr(
            span,
            *ok,
            C::Catch(Box::new(value), Box::new(handler)),
            context.exact(),
        )
    }

    /// Keep a direct unsigned exact conversion and its fault together.
    /// Other results and options retain their ordinary catch/coalesce paths.
    pub(super) fn or_trap_value(
        &mut self,
        mut value: CheckedExpr,
        expected: Option<&Type>,
        span: Span,
    ) -> Result<CheckedExpr> {
        if let Type::Result { ok, .. } = &value.ty
            && ok.unsigned_lane_bits().is_some()
            && !self.program().unsafe_blocks.contains(&value.id)
            && let C::Call(CallTarget::Builtin(BuiltinOp::Simd(op @ SimdOp::Exact)), args) =
                &mut value.kind
            && args[0].value.ty.unsigned_lane_bits().is_some()
        {
            *op = SimdOp::ExactOrTrap;
            return self.finish_expr(span, (**ok).clone(), value.kind, expected);
        }
        let value = self.acquire_pattern_value(value, true)?;
        let trap = self.node(
            span,
            Type::Never,
            C::Call(CallTarget::Builtin(BuiltinOp::Trap), vec![]),
        );
        match self.normalize(&value.ty) {
            Type::Result { ok, err } => {
                if value.acquisition == Some(Acquisition::MatchRead) && !self.is_copy(&ok) {
                    return Err(Diagnostic::invalid(
                        "V1002",
                        "extracting an affine success payload from a named Result requires take",
                    )
                    .at(value.span));
                }
                let handler = CheckedArm {
                    pattern: CheckedPattern {
                        span,
                        ty: *err,
                        kind: CheckedPatternKind::Wildcard,
                    },
                    guard: None,
                    body: trap,
                };
                self.finish_expr(
                    span,
                    *ok,
                    C::Catch(Box::new(value), Box::new(handler)),
                    expected,
                )
            }
            Type::Option(elem) => {
                if value.acquisition == Some(Acquisition::MatchRead) && !self.is_copy(&elem) {
                    return Err(Diagnostic::invalid(
                        "V1002",
                        "extracting an affine payload from a named Option requires take",
                    )
                    .at(value.span));
                }
                self.finish_expr(
                    span,
                    *elem,
                    C::Coalesce(Box::new(value), Box::new(trap)),
                    expected,
                )
            }
            _ => Err(invalid(value.span, "or_trap requires Result or Option")),
        }
    }

    // A written ! header changes what a normal return supplies, not
    // where fail and ? send their error payload.
    pub(super) fn error_target(&self) -> Option<Type> {
        if let Some(err) = &self.err {
            return Some(self.normalize(err));
        }
        match self.normalize(&self.ret) {
            Type::Result { err, .. } => Some(*err),
            _ => None,
        }
    }

    pub(super) fn propagate_value(
        &mut self,
        value: CheckedExpr,
        expected: Option<&Type>,
        span: Span,
    ) -> Result<CheckedExpr> {
        let (ty, failure) = match self.normalize(&value.ty) {
            Type::Result { ok, err } if *err == Type::Never => (*ok, None),
            Type::Result { ok, err } if self.reporting => {
                if !self.reportable(&err) {
                    return Err(invalid(
                        span,
                        format!(
                            "cannot report {} from main; handle the error or map it to a public diagnostic",
                            err.display_name(self.program())
                        ),
                    ));
                }
                (*ok, Some(Exit::Report))
            }
            Type::Result { ok, err } => {
                let error_name = || err.display_in(self.program(), &self.env.generics);
                let target = self.error_target().ok_or_else(|| {
                    invalid(
                        span,
                        format!(
                            "cannot propagate {} here: no enclosing error result",
                            error_name()
                        ),
                    )
                    .hint("Handle the error with `catch` or declare a fallible return type.")
                })?;
                if *err != target {
                    let source = error_name();
                    let target = target.display_in(self.program(), &self.env.generics);
                    return Err(
                        invalid(span, format!("cannot propagate {source} as {target}")).hint(
                            "Use `catch` to handle the error or map it to the declared error type.",
                        ),
                    );
                }
                (*ok, Some(Exit::Fail))
            }
            Type::Option(elem)
                if self.err.is_none() && matches!(self.normalize(&self.ret), Type::Option(_)) =>
            {
                (*elem, Some(Exit::ReturnNone))
            }
            Type::Option(_) => {
                return Err(invalid(
                    span,
                    "cannot propagate None without an Option return",
                ));
            }
            _ => return Err(invalid(span, "? requires a Result or Option operand")),
        };
        if let Some(exit) = failure
            && self.visit.is_some()
        {
            let result = self.route_propagation(span, ty, value, exit)?;
            return self.coerce_expr(result, expected);
        }
        self.finish_expr(
            span,
            ty,
            C::Propagate {
                value: Box::new(value),
                failure,
            },
            expected,
        )
    }

    fn route_propagation(
        &mut self,
        span: Span,
        ok: Type,
        value: CheckedExpr,
        exit: Exit,
    ) -> Result<CheckedExpr> {
        // Only the failure needs a routed transfer. Keep the success path
        // intact, including a projection body that forwards a yield.
        let Type::Result { err, .. } = self.normalize(&value.ty) else {
            let absent = self.route_exit(span, exit, None);
            return Ok(self.node(span, ok, C::Coalesce(Box::new(value), Box::new(absent))));
        };
        let slot = self.local("$failure", *err, false, span);
        let error = self.slot_expr(slot, span);
        let error = self.own(error)?;
        let failure = CheckedArm {
            pattern: self.slot_pattern(slot, span),
            guard: None,
            body: self.route_exit(span, exit, Some(Box::new(error))),
        };
        Ok(self.node(span, ok, C::Catch(Box::new(value), Box::new(failure))))
    }
}

// Only closed, finite shapes. Reporting never calls user Debug code or
// follows storage owned by an opaque or dynamically sized container.
