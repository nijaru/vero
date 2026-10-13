use super::FunctionChecker;
use crate::ast;
use crate::check::call_header::CallHeader;
use crate::ir::{Call, Expr, ExprKind, Passing, PreparedOperand, Ty, origins::Origin};
use crate::source::{Diagnostic, Result, Span};

impl FunctionChecker<'_> {
    #[expect(
        clippy::too_many_arguments,
        reason = "checked call vectors and source operands"
    )]
    pub(super) fn function_call(
        &mut self,
        id: usize,
        types: Vec<Ty>,
        origins: Vec<Origin>,
        prefix: Option<Ty>,
        mut receiver: Option<(Expr, Span)>,
        args: &[ast::Expr],
        span: Span,
    ) -> Result<Expr> {
        let mut header = CallHeader::new(self.program, id, types, origins);
        let signature = header.signature;
        for (longer, shorter) in header.requirements() {
            self.inference.require(longer, shorter);
        }
        if let Some(prefix) = prefix {
            let target = header.ty(&self
                .program
                .implementation_target(id)
                .expect("associated implementation"));
            if !self.inference.applications(
                &prefix,
                &target,
                true,
                &self.program.signatures[self.function].bounds,
            ) {
                return Err(Diagnostic::new(
                    span,
                    "B003",
                    "type prefix does not match the implementation origins",
                ));
            }
            self.validate_inference(span)?;
        }
        let base = self.active_arguments.len();
        let mut values = Vec::new();
        let mut stopped = false;
        let mut isolated = None;
        let mut syntax_args = args.iter();
        for (parameter_id, parameter) in signature.params.iter().enumerate() {
            if stopped && isolated.is_none() {
                isolated = Some((self.hypothetical(), values.len()));
            }
            let contextual = header.ty(&parameter.ty);
            let (value, adjustment_span) = if let Some((value, receiver_span)) = receiver.take() {
                (value, receiver_span)
            } else {
                let syntax = syntax_args.next().expect("checked call arity");
                (self.expr(syntax, None)?, syntax.span)
            };
            let value = self.adjust_declared_argument(
                value,
                &contextual,
                parameter.passing,
                parameter.adjustment,
                adjustment_span,
            )?;
            if self.program.inhabited(&value.ty)
                && !self.inference.numeric_compatible(&value.ty, &contextual)
            {
                return Err(self.mismatch(value.span, &self.inference.ty(&value.ty), &contextual));
            }
            self.expect(&value, &contextual)?;
            if self.program.inhabited(&value.ty) {
                self.retain_origin_evidence(&value.ty, &value.borrowing, false);
                if !self.inference.applications(
                    &value.ty,
                    &contextual,
                    false,
                    &self.program.signatures[self.function].bounds,
                ) {
                    return Err(Diagnostic::new(
                        value.span,
                        "B003",
                        "borrow-containing applications require invariant origins",
                    ));
                }
                if parameter.passing == Passing::Exclusive
                    && let (Some((supplied, _)), Some((required, _))) =
                        (value.ty.borrow(), contextual.borrow())
                {
                    // A writable standalone descriptor slot constrains this call,
                    // not all future replacements of a local inferred descriptor.
                    let supplied = self.inference.resolve(supplied);
                    if !matches!(supplied, Origin::Inferred { .. })
                        && !self.inference.equate(
                            required,
                            supplied,
                            &self.program.signatures[self.function].bounds,
                        )
                    {
                        return Err(Diagnostic::new(
                            value.span,
                            "B003",
                            "borrow-containing applications require invariant origins",
                        ));
                    }
                }
                // Keep evidence for the call's variables even for ordinary root
                // descriptors, whose local slots may independently shorten later.
                for input in self.input_descriptors(
                    parameter_id,
                    parameter.passing,
                    &parameter.ty,
                    (&value).into(),
                ) {
                    if let Some((origin, _)) = input.ty.borrow() {
                        self.inference.supply(header.origin(origin), input.roots);
                    }
                }
            }
            self.validate_inference(value.span)?;
            let value = self.argument_for(value, parameter.passing, &parameter.ty)?;
            stopped |= !self.program.inhabited(&value.ty);
            values.push(PreparedOperand {
                value,
                storage: parameter.passing.storage(),
            });
        }
        if let Some((scope, start)) = isolated {
            self.finish_hypothetical_operands(
                scope,
                values[start..].iter_mut().map(|operand| &mut operand.value),
                span,
            )?;
        }
        if stopped {
            self.active_arguments.truncate(base);
            return Ok(self.invocation(Call::Function(id), values, Ty::Never, span));
        }
        for origin in &mut header.origins {
            *origin = self.inference.resolve(*origin);
        }
        let values = signature
            .params
            .iter()
            .zip(values)
            .map(|(parameter, mut operand)| {
                operand.value = self.coerce(operand.value, &header.ty(&parameter.ty))?;
                Ok(operand)
            })
            .collect::<crate::source::Result<Vec<_>>>()?;
        let output_ty = header.ty(&signature.result);
        if !values
            .iter()
            .all(|operand| self.program.inhabited(&operand.value.ty))
            || !self.program.inhabited(&output_ty)
        {
            self.active_arguments.truncate(base);
            let mut invocation = self.invocation(Call::Function(id), values, output_ty, span);
            if let ExprKind::Call {
                origins: actual,
                types,
                ..
            } = &mut invocation.kind
            {
                *actual = header.origins;
                *types = header.types;
            }
            return Ok(invocation);
        }
        let operands = values
            .iter()
            .map(|operand| super::inputs::Operand::from(&operand.value))
            .collect::<Vec<_>>();
        let result = self.function_effects(
            &header,
            &operands,
            &crate::ir::capabilities::CallSite::Source(span),
        )?;
        self.active_arguments.truncate(base);
        let mut invocation = self.invocation(Call::Function(id), values, output_ty, span);
        if let ExprKind::Call {
            origins: actual,
            types,
            ..
        } = &mut invocation.kind
        {
            *actual = header.origins;
            *types = header.types;
        }
        invocation.borrowing = result;
        Ok(invocation)
    }
}
