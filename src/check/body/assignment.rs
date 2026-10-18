use super::FunctionChecker;
use crate::{
    ast,
    ir::{self, ExprKind, OperandStorage, PreparedOperand, Ty},
    source::{Diagnostic, Result, Span},
};

impl FunctionChecker<'_> {
    pub(super) fn assignment(
        &mut self,
        target: &ast::Expr,
        value: &ast::Expr,
        span: Span,
    ) -> Result<ir::Stmt> {
        // Context comes from lexical elaboration, not an early storage read.
        // A terminal target supplies no type context for its prepared prefix.
        let ty = self.typing.ty(target.span).clone();
        let expected = self.program.inhabited(&ty).then_some(&ty);
        let value = self.expr(value, expected)?;
        let value = self.own(value)?;
        if !self.program.inhabited(&value.ty) {
            return Ok(ir::Stmt::Expr(value));
        }

        let held = self.active_values.len();
        self.active_values
            .extend(value.borrowing.positions().cloned());
        let target = self.expr_access(target, None, false)?;
        if !self.program.inhabited(&target.ty) {
            self.active_values.truncate(held);
            // Keep the initialized RHS in the abandoned expression's cleanup
            // region. Taking the prefix into its prepared slot is a transfer,
            // not a second evaluation or a replacement of any target.
            return Ok(ir::Stmt::Expr(self.expression(
                Ty::Never,
                ExprKind::Sequence {
                    prefix: vec![PreparedOperand {
                        value,
                        storage: OperandStorage::Owned,
                    }],
                    terminal: Box::new(target),
                },
                span,
            )));
        }

        let value = self.coerce(value, &target.ty)?;
        let place = target.place.as_ref().ok_or_else(|| {
            Diagnostic::new(target.span, "B004", "assignment needs a storage place")
        })?;
        self.writable_storage(place, target.span)?;
        if place.local().is_none() || !place.fields.is_empty() {
            self.available(place, target.span)?;
        }
        // Reject self-retention at the store boundary before its held DATA
        // also manifests as a conflicting access to the displaced owner.
        self.check_storage_retention(
            place,
            self.retained_loans(value.borrowing.loans()),
            value.span,
        )?;
        self.conflict(place, true, target.span)?;
        if self
            .loans
            .temporary(self.retained_loans(value.borrowing.loans()))
        {
            return Err(Diagnostic::new(
                value.span,
                "B003",
                "view would outlive its owner",
            ));
        }
        self.replace_contents(place, &target.ty, &value.borrowing, value.span, span)?;
        if let Some(local) = place.local()
            && place.fields.is_empty()
        {
            let state = self.states.get_mut(&local).expect("binding");
            state.initialization = super::Initialization::Initialized;
            state.moved_at = None;
        }
        self.active_values.truncate(held);
        Ok(ir::Stmt::Assign {
            target: Box::new(target),
            value,
        })
    }

    fn replace_contents(
        &mut self,
        place: &ir::Place,
        ty: &Ty,
        value: &ir::borrowing::Borrowing,
        value_span: Span,
        assignment: Span,
    ) -> Result<()> {
        let Some(choices) = self.address_choices(place) else {
            self.replacement_uses(place, ty, assignment)?;
            return self.store_contents(place, &[], value, false, value_span);
        };
        self.selected_address_effects(choices, assignment, |checker, selected| {
            checker.replacement_uses(selected, ty, assignment)?;
            checker.store_contents(selected, &[], value, false, value_span)?;
            Ok(ir::borrowing::Borrowing::default())
        })?;
        Ok(())
    }
}
