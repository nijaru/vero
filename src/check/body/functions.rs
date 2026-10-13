use super::FunctionChecker;
use super::preparation::CallOperand;
use crate::ast;
use crate::check::call_header::CallHeader;
use crate::ir::{Call, Expr, ExprKind, Passing, Ty, origins::Origin};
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
            let value = if let Some((value, receiver_span)) = receiver.take() {
                self.prepare_receiver(value, &contextual, receiver_span)?
            } else {
                let syntax = syntax_args.next().expect("checked call arity");
                if let ast::ExprKind::Borrow {
                    exclusive: true,
                    place,
                } = &syntax.kind
                {
                    let address = self.expr_access(place, None, false)?;
                    self.reserve_call_address(address, syntax.span, false)?
                } else {
                    CallOperand::Value(Box::new(self.expr(syntax, None)?))
                }
            };
            let (ty, value_span) = self.call_operand_type(&value);
            let ty = ty.clone();
            if self.program.inhabited(&ty) && !self.inference.numeric_compatible(&ty, &contextual) {
                return Err(self.mismatch(value_span, &self.inference.ty(&ty), &contextual));
            }
            if let CallOperand::Value(actual) = &value {
                self.expect(actual, &contextual)?;
                self.retain_origin_evidence(&actual.ty, &actual.borrowing, false);
            } else if !self.compatible_contents(&ty, &Default::default(), &contextual, false) {
                return Err(self.mismatch(value_span, &ty, &contextual));
            }
            if self.program.inhabited(&ty) {
                if !self.inference.applications(
                    &ty,
                    &contextual,
                    false,
                    &self.program.signatures[self.function].bounds,
                ) {
                    return Err(Diagnostic::new(
                        value_span,
                        "B003",
                        "borrow-containing applications require invariant origins",
                    ));
                }
                // Keep evidence for the call's variables even for ordinary root
                // descriptors, whose local slots may independently shorten later.
                if let CallOperand::Value(actual) = &value {
                    for input in self.input_descriptors(
                        parameter_id,
                        Passing::Take,
                        &parameter.ty,
                        actual.as_ref().into(),
                    ) {
                        if let Some((origin, _)) = input.ty.borrow() {
                            self.inference.supply(header.origin(origin), input.roots);
                        }
                    }
                }
            }
            self.validate_inference(value_span)?;
            let value = match value {
                CallOperand::Value(value) => CallOperand::Value(Box::new(self.argument_for(
                    *value,
                    Passing::Take,
                    &parameter.ty,
                )?)),
                reserved => reserved,
            };
            stopped |= !self.program.inhabited(&ty);
            values.push(value);
        }
        let mut values = self.unpack_call_operands(base, values);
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
        let formal = signature
            .params
            .iter()
            .map(|parameter| parameter.ty.clone())
            .collect::<Vec<_>>();
        self.activate_call_operands(&mut values, &formal)?;
        for (id, (parameter, operand)) in signature.params.iter().zip(&values).enumerate() {
            for input in
                self.input_descriptors(id, Passing::Take, &parameter.ty, (&operand.value).into())
            {
                if let Some((origin, _)) = input.ty.borrow() {
                    self.inference.supply(header.origin(origin), input.roots);
                }
            }
        }
        self.validate_inference(span)?;
        for origin in &mut header.origins {
            *origin = self.inference.resolve(*origin);
        }
        let values = signature
            .params
            .iter()
            .zip(values)
            .map(|(parameter, mut operand)| {
                operand.value = self.coerce(operand.value, &header.ty(&parameter.ty))?;
                if matches!(
                    operand.storage,
                    crate::ir::OperandStorage::ReservedReference { .. }
                ) {
                    while let ExprKind::Coerce(inner) = operand.value.kind {
                        operand.value.kind = inner.kind;
                    }
                    assert!(
                        matches!(operand.value.kind, ExprKind::Borrow(_)),
                        "canonical activation recipe"
                    );
                }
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
