use super::call::CallHint;
use super::*;

type ErrorVariant = (Type, EnumId, usize);

impl Body<'_, '_> {
    fn reportable(&self, ty: &Type) -> bool {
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
    fn result_operand(&mut self, inner: &ast::Expr, context: CallHint<'_>) -> Result<CheckedExpr> {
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
            E::Call(callee, args) => self.call(callee, args, hint, inner.span, None),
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
        let value = self.result_operand(inner, context)?;
        let value = self.acquire_sum_value(value)?;
        self.propagate_value(value, context.exact(), span, false)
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
            cleanup: Vec::new(),
        };
        if !self.irrefutable(&handler.pattern) {
            return Err(invalid(
                handler.pattern.span,
                "catch pattern must cover every error",
            ));
        }
        self.finish_expr(
            span,
            *ok,
            C::Catch(Box::new(value), Box::new(handler)),
            context.exact(),
        )
    }

    pub(super) fn propagate_value(
        &mut self,
        value: CheckedExpr,
        expected: Option<&Type>,
        span: Span,
        exact: bool,
    ) -> Result<CheckedExpr> {
        let ret = self.normalize(&self.ret);
        let enclosing_error = self
            .err
            .as_ref()
            .map(|e| (self.normalize(e), Exit::Fail))
            .or_else(|| match &ret {
                Type::Result { err, .. } => Some(((**err).clone(), Exit::ReturnErr)),
                _ => None,
            });
        let mut conversion = None;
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
                // Keep both payloads in the full expression. Binding the
                // error in a synthetic match arm would require its backing
                // to outlive a local, even though reporting retains nothing.
                let exit = self.route_exit(span, Exit::Return, None);
                return self.finish_expr(
                    span,
                    *ok,
                    C::ReportOrReturn(Box::new(value), Box::new(exit)),
                    expected,
                );
            }
            Type::Result { ok, err } => {
                let error_name = || err.display_in(self.program(), &self.env.generics);
                let (target, exit) = enclosing_error.ok_or_else(|| {
                    invalid(
                        span,
                        format!(
                            "cannot propagate {} here: no enclosing error result",
                            error_name()
                        ),
                    )
                    .hint(if exact {
                        "Declare a fallible return type or read the cursor explicitly to handle errors."
                    } else {
                        "Handle the error with `catch` or declare a fallible return type."
                    })
                })?;
                if *err != target {
                    let variant = if exact {
                        None
                    } else {
                        self.error_variant(&target, &err)
                    };
                    let Some((id, index)) = variant else {
                        let source = error_name();
                        let target = target.display_in(self.program(), &self.env.generics);
                        return Err(invalid(span, format!("cannot propagate {source} as {target}"))
                            .hint(if exact {
                                "A fallible loop requires the same error type. Read the cursor explicitly to convert it."
                            } else {
                                "Use `catch` to handle the error or map it to the declared error type."
                            }));
                    };
                    // The parser ends the propagation span at the ASCII `?`.
                    self.checker.note_from_variant(
                        Span {
                            start: span.end - 1,
                            ..span
                        },
                        id,
                        index,
                    );
                    conversion = Some((target, id, index));
                }
                (*ok, Some(exit))
            }
            Type::Option(elem) if self.err.is_none() && matches!(ret, Type::Option(_)) => {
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
            && (self.visit.is_some() || conversion.is_some())
        {
            let result = self.match_propagation(span, ty, value, exit, conversion)?;
            return self.coerce_expr(result, expected);
        }
        self.finish_expr(
            span,
            ty,
            C::Propagate {
                value: Box::new(value),
                failure,
                cleanup: Vec::new(),
            },
            expected,
        )
    }

    fn error_variant(&self, target: &Type, source: &Type) -> Option<(EnumId, usize)> {
        let Type::Enum(id, args) = target else {
            return None;
        };
        let mut matches = self.program().enums[id.0]
            .variants
            .iter()
            .enumerate()
            .filter(|(_, variant)| {
                variant.from
                    && match &variant.payload {
                        VariantPayload::Tuple(types) => {
                            self.normalize(&types[0].substitute(args)) == *source
                        }
                        _ => unreachable!("validated @from variant"),
                    }
            });
        let (index, _) = matches.next()?;
        if matches.next().is_some() {
            return None;
        }
        Some((*id, index))
    }

    fn match_propagation(
        &mut self,
        span: Span,
        ok: Type,
        value: CheckedExpr,
        exit: Exit,
        conversion: Option<ErrorVariant>,
    ) -> Result<CheckedExpr> {
        let (ok_case, err_case, err) = match self.normalize(&value.ty) {
            Type::Result { err, .. } => (VariantId::Ok, VariantId::Err, Some(*err)),
            Type::Option(_) => (VariantId::Some, VariantId::None, None),
            _ => unreachable!(),
        };
        let ok_slot = self.local("$success", ok.clone(), false, span);
        let ok_value = self.slot_expr(ok_slot, span);
        let ok_value = self.own(ok_value)?;
        let success = CheckedArm {
            pattern: CheckedPattern {
                ty: value.ty.clone(),
                span,
                kind: Pat::Variant(ok_case, vec![(0, self.slot_pattern(ok_slot, span))]),
            },
            guard: None,
            body: ok_value,
            cleanup: Vec::new(),
        };
        let (parts, error) = if let Some(err) = err {
            let slot = self.local("$failure", err, false, span);
            let error = self.slot_expr(slot, span);
            let error = self.own(error)?;
            let error = if let Some((target, id, index)) = conversion {
                self.node(
                    span,
                    target,
                    C::Variant(VariantId::Enum(id, index), vec![(0, error)]),
                )
            } else {
                error
            };
            (
                vec![(0, self.slot_pattern(slot, span))],
                Some(Box::new(error)),
            )
        } else {
            (Vec::new(), None)
        };
        let failure = CheckedArm {
            pattern: CheckedPattern {
                ty: value.ty.clone(),
                span,
                kind: Pat::Variant(err_case, parts),
            },
            guard: None,
            body: self.route_exit(span, exit, error),
            cleanup: Vec::new(),
        };
        Ok(self.node(span, ok, C::Match(Box::new(value), vec![success, failure])))
    }
}

// Only closed, finite shapes. Reporting never calls user Debug code or
// follows storage owned by an opaque or dynamically sized container.
