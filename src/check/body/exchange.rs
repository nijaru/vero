use super::FunctionChecker;
use crate::ast;
use crate::ir::{Builtin, Call, Expr, ExprKind, Passing, Ty};
use crate::source::{Diagnostic, Result, Span};

impl FunctionChecker<'_> {
    pub(super) fn exchange(
        &mut self,
        builtin: Builtin,
        explicit: Option<&[ast::TypeArg]>,
        syntax: &[ast::Expr],
        span: Span,
    ) -> Result<Expr> {
        if syntax.len() != 2 {
            return Err(Diagnostic::new(
                span,
                "T001",
                "exchange requires two arguments",
            ));
        }
        let annotation = match explicit {
            None => None,
            Some([ast::TypeArg::Type(ty)]) => Some(self.local_type(ty)?),
            Some(_) => {
                return Err(Diagnostic::new(
                    span,
                    "T001",
                    "exchange requires one type argument",
                ));
            }
        };
        let base = self.active_arguments.len();
        let values = self.active_values.len();
        let mut left = self.expr_access(&syntax[0], None, false)?;
        if let Some(ty) = &annotation {
            left = self.exchange_operand(left, ty)?;
        }
        let continuing = self.program.inhabited(&left.ty);
        if continuing {
            self.reserve_exclusive(&left)?;
            self.freeze_address(&mut left);
            left.borrowing = self.freeze_value(&left.borrowing, left.span);
            self.active_values
                .extend(left.borrowing.positions().cloned());
        }
        let isolated = (!continuing).then(|| self.hypothetical());
        let expected = annotation
            .as_ref()
            .or_else(|| continuing.then_some(&left.ty));
        self.capabilities.forget_expression(syntax[1].span);
        let mut right = self.expr_context(
            &syntax[1],
            expected,
            matches!(builtin, Builtin::Replace),
            false,
        )?;
        if let Some(ty) = expected {
            right = self.exchange_operand(right, ty)?;
        }
        let passes = vec![
            Passing::Exclusive,
            if matches!(builtin, Builtin::Replace) {
                Passing::Take
            } else {
                Passing::Exclusive
            },
        ];
        if self.program.inhabited(&right.ty) {
            if matches!(builtin, Builtin::Replace) {
                // Relocation exercises storage, not embedded referents. Ordinary
                // call argument checking would invent a callee's referent uses.
                right = self.own(right)?;
                for place in self
                    .loans
                    .places(self.retained_loans(right.borrowing.loans()))
                {
                    self.available(&place, right.span)?;
                }
            } else {
                self.reserve_exclusive(&right)?;
                self.freeze_address(&mut right);
            }
        }
        if let Some(scope) = isolated {
            self.finish_hypothetical_operands(scope, [&mut right], span)?;
        }
        self.active_arguments.truncate(base);
        self.active_values.truncate(values);
        let output = if matches!(builtin, Builtin::Replace) {
            left.ty.clone()
        } else {
            Ty::Unit
        };
        let mut value = self.invocation(
            Call::Builtin(builtin),
            vec![left, right],
            passes,
            output,
            span,
        );
        let ExprKind::Call { args, .. } = &value.kind else {
            return Ok(value);
        };
        let left_place = args[0].place.as_ref().expect("initialized exchange target");
        let right = &args[1];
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
                left_place,
                self.retained_loans(right.borrowing.loans()),
                span,
            )?;
            // Snapshot the displaced DATA before replacing its current positions.
            value.borrowing = self.freeze_value(&args[0].borrowing, span);
            self.store_contents(left_place, &[], &right.borrowing, false, span)?;
        } else {
            let right_place = right.place.as_ref().expect("initialized swap target");
            let left_addresses = self.physical(left_place);
            let right_addresses = self.physical(right_place);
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
            self.check_storage_retention(
                left_place,
                self.retained_loans(right.borrowing.loans()),
                span,
            )?;
            self.check_storage_retention(
                right_place,
                self.retained_loans(args[0].borrowing.loans()),
                span,
            )?;
            let left_contents = self.freeze_value(&args[0].borrowing, args[0].span);
            let right_contents = self.freeze_value(&right.borrowing, right.span);
            self.store_contents(left_place, &[], &right_contents, false, span)?;
            self.store_contents(right_place, &[], &left_contents, false, span)?;
        }
        Ok(value)
    }

    fn exchange_operand(&mut self, value: Expr, expected: &Ty) -> Result<Expr> {
        if !self.program.inhabited(&value.ty) {
            return self.coerce(value, expected);
        }
        if !self.inference.numeric_equations(&value.ty, expected)
            || self.inference.ty(&value.ty).physical() != self.inference.ty(expected).physical()
        {
            return Err(self.mismatch(
                value.span,
                &self.inference.ty(&value.ty),
                &self.inference.ty(expected),
            ));
        }
        if !self.inference.applications(
            &value.ty,
            expected,
            true,
            &self.program.signatures[self.function].bounds,
        ) {
            return Err(Diagnostic::new(
                value.span,
                "B003",
                "exchange requires invariant embedded origins",
            ));
        }
        self.coerce(value, expected)
    }
}
