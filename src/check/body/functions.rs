use super::FunctionChecker;
use crate::ast;
use crate::check::call_header::CallHeader;
use crate::ir::{Call, Expr, ExprKind, Passing, Ty, origins::Origin};
use crate::source::{Diagnostic, Result, Span};

impl FunctionChecker<'_> {
    pub(super) fn function_call(
        &mut self,
        id: usize,
        origins: Vec<Origin>,
        prefix: Option<Ty>,
        mut receiver: Option<(Expr, Span)>,
        args: &[ast::Expr],
        span: Span,
    ) -> Result<Expr> {
        let mut header = CallHeader::new(self.program, id, origins);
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
        let mut passes = Vec::new();
        let mut stopped = false;
        let mut isolated = None;
        let mut syntax_args = args.iter();
        for (parameter_id, parameter) in signature.params.iter().enumerate() {
            if stopped && isolated.is_none() {
                isolated = Some((self.hypothetical(), values.len()));
            }
            let contextual = header.ty(&parameter.ty);
            let value = if let Some((value, receiver_span)) = receiver.take() {
                self.adjust_receiver(value, &contextual, parameter.passing, receiver_span)?
            } else {
                self.expr(
                    syntax_args.next().expect("checked call arity"),
                    if parameter.ty.borrow().is_some() {
                        None
                    } else {
                        Some(&contextual)
                    },
                )?
            };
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
                    self.inference.supply(
                        header.origin(input.ty.borrow().expect("incoming descriptor").0),
                        input.roots,
                    );
                }
            }
            self.validate_inference(value.span)?;
            let value = self.argument(value, parameter.passing)?;
            stopped |= !self.program.inhabited(&value.ty);
            values.push(value);
            passes.push(parameter.passing);
        }
        if let Some((scope, start)) = isolated {
            self.finish_hypothetical_operands(scope, &mut values[start..], span)?;
        }
        if stopped {
            self.active_arguments.truncate(base);
            return Ok(self.invocation(Call::Function(id), values, passes, Ty::Never, span));
        }
        for origin in &mut header.origins {
            *origin = self.inference.resolve(*origin);
        }
        let values = signature
            .params
            .iter()
            .zip(values)
            .map(|(parameter, value)| self.coerce(value, &header.ty(&parameter.ty)))
            .collect::<crate::source::Result<Vec<_>>>()?;
        let output_ty = header.ty(&signature.result);
        if !values.iter().all(|value| self.program.inhabited(&value.ty))
            || !self.program.inhabited(&output_ty)
        {
            self.active_arguments.truncate(base);
            let mut invocation =
                self.invocation(Call::Function(id), values, passes, output_ty, span);
            if let ExprKind::Call {
                origins: actual, ..
            } = &mut invocation.kind
            {
                *actual = header.origins;
            }
            return Ok(invocation);
        }
        let operands = values
            .iter()
            .map(super::inputs::Operand::from)
            .collect::<Vec<_>>();
        let result = self.function_effects(
            &header,
            &operands,
            &crate::ir::capabilities::CallSite::Source(span),
        )?;
        self.active_arguments.truncate(base);
        let mut invocation = self.invocation(Call::Function(id), values, passes, output_ty, span);
        if let ExprKind::Call {
            origins: actual, ..
        } = &mut invocation.kind
        {
            *actual = header.origins;
        }
        invocation.borrowing = result;
        Ok(invocation)
    }
}
