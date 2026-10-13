use super::{
    FunctionChecker,
    preparation::{CallEntitlement, CallOperand},
};
use crate::ast;
use crate::ir::{Builtin, Call, Expr, ExprKind, Ty, loans::Access};
use crate::source::{Diagnostic, Result, Span};

impl FunctionChecker<'_> {
    pub(super) fn exchange(
        &mut self,
        builtin: Builtin,
        annotation: Option<Ty>,
        syntax: &[ast::Expr],
        span: Span,
    ) -> Result<Expr> {
        let base = self.active_arguments.len();
        let values = self.active_values.len();
        let left = self.exchange_call_operand(&syntax[0])?;
        let (left_ty, left_span) = self.call_operand_type(&left);
        let continuing = self.program.inhabited(&left_ty);
        let referent = if continuing {
            Some(self.exchange_referent(&left_ty, left_span)?)
        } else {
            None
        };
        let expected = annotation.as_ref().or(referent.as_ref());
        let left = self.prepare_exchange_target(left, expected)?;
        if continuing {
            // Replacement returns the old owner and swap transports it. Keep
            // its validity live through later evaluation without exercising its
            // embedded referents or freezing an obsolete payload snapshot.
            let place = match &left {
                CallOperand::Value(value) => self.referent_place(value),
                CallOperand::Reserved(index) => {
                    let super::preparation::Preparation::Reservation(pending) =
                        &self.active_arguments[*index]
                    else {
                        unreachable!()
                    };
                    pending.address.place.clone().expect("exchange address")
                }
            };
            let contents = self.contents(&place, referent.as_ref().unwrap(), left_span);
            self.active_values.extend(contents.positions().cloned());
        }
        let isolated = (!continuing).then(|| self.hypothetical());
        self.capabilities.forget_expression(syntax[1].span);
        let right = if matches!(builtin, Builtin::Swap) {
            let right = self.exchange_call_operand(&syntax[1])?;
            self.prepare_exchange_target(right, expected)?
        } else {
            // Incoming T is transported whole. Its embedded references are not
            // a callee's permission to exercise their referents.
            let right = self.exchange_call_operand(&syntax[1])?;
            match right {
                CallOperand::Value(mut value) => {
                    if let Some(expected) = expected {
                        *value = self.exchange_operand(*value, expected)?;
                    }
                    if self.program.inhabited(&value.ty) {
                        *value = self.own(*value)?;
                        for place in self
                            .loans
                            .places(self.retained_loans(value.borrowing.loans()))
                        {
                            self.available(&place, value.span)?;
                        }
                        self.active_values
                            .extend(value.borrowing.positions().cloned());
                    }
                    CallOperand::Value(value)
                }
                CallOperand::Reserved(index) => {
                    let (ty, span) = self.call_operand_type(&CallOperand::Reserved(index));
                    if let Some(expected) = expected {
                        self.exchange_type(&ty, expected, span)?;
                    }
                    CallOperand::Reserved(index)
                }
            }
        };
        let mut args = self.unpack_call_operands(base, vec![left, right]);
        if let Some(scope) = isolated {
            self.finish_hypothetical_operands(scope, [&mut args[1].value], span)?;
        }
        let stopped = args
            .iter()
            .any(|arg| !self.program.inhabited(&arg.value.ty));
        let output = if matches!(builtin, Builtin::Replace) {
            expected.cloned().unwrap_or(Ty::Never)
        } else {
            Ty::Unit
        };
        if !stopped {
            let formal = args
                .iter()
                .map(|arg| arg.value.ty.clone())
                .collect::<Vec<_>>();
            self.activate_call_operands(&mut args, &formal, CallEntitlement::InitializedStorage)?;
            // Embedded origins are invariant; outer descriptor regions remain
            // independent. Coercion preserves the canonical captured recipe.
            if let Some(expected) = expected {
                args = args
                    .into_iter()
                    .enumerate()
                    .map(|(index, arg)| {
                        let target = index == 0 || matches!(builtin, Builtin::Swap);
                        let ty = if target {
                            let mut ty = arg.value.ty.clone();
                            let Ty::Reference { referent, .. } = &mut ty else {
                                unreachable!()
                            };
                            **referent = expected.clone();
                            ty
                        } else {
                            expected.clone()
                        };
                        self.coerce_call_operand(arg, &ty)
                    })
                    .collect::<Result<Vec<_>>>()?;
            }
        }
        self.active_arguments.truncate(base);
        self.active_values.truncate(values);
        let mut value = self.invocation(Call::Builtin(builtin), args, output, span);
        let ExprKind::Call { args, .. } = &value.kind else {
            return Ok(value);
        };
        let left_place = self.referent_place(&args[0].value);
        let left_contents = self.contents(&left_place, &output_for_target(&args[0].value.ty), span);
        let right = &args[1].value;
        if matches!(builtin, Builtin::Replace) {
            if self
                .loans
                .temporary(self.retained_loans(right.borrowing.loans()))
            {
                return Err(Diagnostic::new(
                    right.span,
                    "B003",
                    "writable storage cannot retain a temporary owner; bind the owner first",
                ));
            }
            self.check_storage_retention(
                &left_place,
                self.retained_loans(right.borrowing.loans()),
                span,
            )?;
            value.borrowing = self.freeze_value(&left_contents, span);
            self.store_contents(&left_place, &[], &right.borrowing, false, span)?;
        } else {
            let right_place = self.referent_place(right);
            let left_addresses = self.physical(&left_place);
            let right_addresses = self.physical(&right_place);
            if left_addresses
                .iter()
                .any(|left| right_addresses.iter().any(|right| left.overlaps(right)))
            {
                return Err(Diagnostic::new(
                    span,
                    "B002",
                    "swap requires nonoverlapping storage",
                ));
            }
            let right_contents = self.contents(&right_place, &output_for_target(&right.ty), span);
            self.check_storage_retention(
                &left_place,
                self.retained_loans(right_contents.loans()),
                span,
            )?;
            self.check_storage_retention(
                &right_place,
                self.retained_loans(left_contents.loans()),
                span,
            )?;
            let left_contents = self.freeze_value(&left_contents, args[0].value.span);
            let right_contents = self.freeze_value(&right_contents, right.span);
            self.store_contents(&left_place, &[], &right_contents, false, span)?;
            self.store_contents(&right_place, &[], &left_contents, false, span)?;
        }
        Ok(value)
    }

    fn exchange_call_operand(&mut self, syntax: &ast::Expr) -> Result<CallOperand> {
        if let ast::ExprKind::Borrow {
            place,
            exclusive: true,
        } = &syntax.kind
        {
            let address = self.expr_access(place, None, false)?;
            self.reserve_call_address(address, syntax.span, false)
        } else {
            Ok(CallOperand::Value(Box::new(self.expr(syntax, None)?)))
        }
    }

    fn exchange_referent(&self, ty: &Ty, span: Span) -> Result<Ty> {
        match ty {
            Ty::Reference {
                access: Access::Exclusive,
                referent,
                ..
            } => Ok(*referent.clone()),
            _ => Err(Diagnostic::new(
                span,
                "T001",
                "exchange target requires an explicit exclusive reference",
            )),
        }
    }

    fn prepare_exchange_target(
        &mut self,
        operand: CallOperand,
        expected: Option<&Ty>,
    ) -> Result<CallOperand> {
        let (ty, span) = self.call_operand_type(&operand);
        if !self.program.inhabited(&ty) {
            return Ok(operand);
        }
        let referent = self.exchange_referent(&ty, span)?;
        if let Some(expected) = expected {
            self.exchange_type(&referent, expected, span)?;
        }
        match operand {
            CallOperand::Value(value) => {
                let value = self.own(*value)?;
                self.prepare_call_reference(
                    (&value).into(),
                    &value.ty,
                    &crate::ir::capabilities::CallSite::Source(span),
                    CallEntitlement::InitializedStorage,
                )?;
                Ok(CallOperand::Value(Box::new(value)))
            }
            reserved => Ok(reserved),
        }
    }

    fn exchange_type(&mut self, actual: &Ty, expected: &Ty, span: Span) -> Result<()> {
        if !self.inference.numeric_compatible(actual, expected)
            || self.inference.ty(actual).physical() != self.inference.ty(expected).physical()
        {
            return Err(self.mismatch(
                span,
                &self.inference.ty(actual),
                &self.inference.ty(expected),
            ));
        }
        if !self.inference.applications(
            actual,
            expected,
            true,
            &self.program.signatures[self.function].bounds,
        ) {
            return Err(Diagnostic::new(
                span,
                "B003",
                "exchange requires invariant embedded origins",
            ));
        }
        Ok(())
    }

    fn exchange_operand(&mut self, value: Expr, expected: &Ty) -> Result<Expr> {
        if self.program.inhabited(&value.ty) {
            self.exchange_type(&value.ty, expected, value.span)?;
        }
        self.coerce(value, expected)
    }
}

fn output_for_target(ty: &Ty) -> Ty {
    let Ty::Reference { referent, .. } = ty else {
        unreachable!("exchange reference target")
    };
    *referent.clone()
}
