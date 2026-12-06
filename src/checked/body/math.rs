use super::{expr::untyped_number, *};

impl Body<'_, '_> {
    pub(super) fn math_call(
        &mut self,
        op: MathOp,
        receiver: Option<CheckedExpr>,
        args: &[&ast::Expr],
        explicit: bool,
        expected: Option<&Type>,
        span: Span,
    ) -> Result<(Type, C)> {
        if explicit {
            return Err(invalid(span, "math intrinsics do not take type arguments"));
        }
        if self.checker.is_constant_context() {
            return Err(invalid(span, "math intrinsic calls are not const fn calls"));
        }
        let n = op.parameters().len();
        let offset = usize::from(receiver.is_some());
        if args.len() + offset != n {
            return Err(invalid(
                span,
                format!("{} requires {n} operands", op.name()),
            ));
        }
        let (anchor, index) = if let Some(receiver) = receiver {
            (
                CheckedArgument {
                    parameter: 0,
                    acquisition: Acquisition::Copy,
                    value: receiver,
                },
                0,
            )
        } else {
            let hint = expected
                .filter(|_| !op.is_predicate())
                .map(|ty| self.normalize(ty))
                .filter(|ty| op.supports(ty));
            // As for the scalar operators, a non-literal can constrain preceding
            // untyped literals. Emit arguments in written order regardless.
            let index = if hint.is_some() {
                0
            } else {
                args.iter()
                    .position(|arg| !untyped_number(arg))
                    .unwrap_or(0)
            };
            (
                self.argument(args[index], index, ParamIntent::Read, hint.as_ref())?,
                index,
            )
        };
        let ty = self.normalize(&anchor.value.ty);
        if !op.supports(&ty) {
            let types = if op.accepts_integer() {
                "integer, f32 or f64"
            } else {
                "f32 or f64"
            };
            return Err(invalid(
                anchor.value.span,
                format!("{} requires {types} operands", op.name()),
            ));
        }
        let mut anchor = Some(anchor);
        let values = (0..n)
            .map(|parameter| {
                if parameter == index {
                    Ok(anchor.take().unwrap())
                } else {
                    self.argument(
                        args[parameter - offset],
                        parameter,
                        ParamIntent::Read,
                        Some(&ty),
                    )
                }
            })
            .collect::<Result<_>>()?;
        Ok((
            op.result(ty),
            C::Call(CallTarget::Builtin(BuiltinOp::Math(op)), values),
        ))
    }
}
