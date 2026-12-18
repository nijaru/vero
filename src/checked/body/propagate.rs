use super::*;

type ErrorVariant = (Type, EnumId, usize);

impl Body<'_, '_> {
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
            let arg = self.argument(
                &arg.value,
                index,
                ParamIntent::Read,
                (index == 1).then_some(&Type::Str),
            )?;
            if index == 0 && !reportable(self.program(), &arg.value.ty) {
                return Err(invalid(
                    arg.value.span,
                    format!(
                        "cannot report {}",
                        arg.value.ty.display_name(self.program())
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

    pub(super) fn propagate(
        &mut self,
        inner: &ast::Expr,
        expected: Option<&Type>,
        span: Span,
    ) -> Result<CheckedExpr> {
        self.ensure_transfer(span)?;
        let value = self.sum_value(inner, None)?;
        self.propagate_value(value, expected, span, false)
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
        let incompatible = || {
            invalid(
                span,
                "? requires an enclosing compatible Result or Option return",
            )
        };
        let mut conversion = None;
        let (ty, failure) = match self.normalize(&value.ty) {
            Type::Result { ok, err } if *err == Type::Never => (*ok, None),
            Type::Result { ok, err } if self.reporting => {
                if !reportable(self.program(), &err) {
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
                let (target, exit) = enclosing_error.ok_or_else(incompatible)?;
                if *err != target {
                    if exact {
                        return Err(invalid(
                            span,
                            "fallible loop requires the same error type; use an explicit read to convert it",
                        ));
                    }
                    let (target, id, index) =
                        self.error_variant(target, &err).ok_or_else(incompatible)?;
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
            _ => return Err(incompatible()),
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

    fn error_variant(&self, target: Type, source: &Type) -> Option<ErrorVariant> {
        let Type::Enum(id, args) = &target else {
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
        let id = *id;
        Some((target, id, index))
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
fn reportable(program: &CheckedProgram, ty: &Type) -> bool {
    let accepts = |ty: &Type| reportable(program, ty);
    match ty {
        Type::Void
        | Type::Never
        | Type::Bool
        | Type::Str
        | Type::Text
        | Type::NumericError
        | Type::SliceError => true,
        Type::Struct(id, args) => program.structs[id.0]
            .fields
            .iter()
            .all(|field| field.is_pub && accepts(&field.ty.substitute(args))),
        Type::Enum(id, args) => super::super::types::enum_payload_types(&program.enums[id.0], args)
            .iter()
            .all(accepts),
        Type::Option(item) => accepts(item),
        Type::Result { ok, err } => accepts(ok) && accepts(err),
        Type::Tuple(fields) => fields.iter().all(accepts),
        _ => ty.integer_layout().is_some(),
    }
}
