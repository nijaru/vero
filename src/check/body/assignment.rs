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
        self.replacement_available(place, target.span)?;
        // Reject self-retention at the store boundary before its held DATA
        // also manifests as a conflicting access to the displaced owner.
        self.check_storage_retention(
            place,
            self.retained_places(value.borrowing.positions().cloned()),
            value.span,
        )?;
        self.conflict(place, true, target.span)?;
        if self.ephemeral_borrow(self.retained_places(value.borrowing.positions().cloned())) {
            return Err(Diagnostic::new(
                value.span,
                "B003",
                "view would outlive its owner",
            ));
        }
        self.replace_contents(place, &target.ty, &value.borrowing, value.span, span, held)?;
        self.set_owned_subtree(place, true);
        if let Some(local) = place.local() {
            self.states
                .get_mut(&local)
                .expect("binding")
                .moved_at
                .retain(|path, _| !path.starts_with(&place.fields));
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
        held: usize,
    ) -> Result<()> {
        if let Some(choices) = self.address_choices(place) {
            self.selected_address_effects(choices, assignment, |checker, selected| {
                checker.install_contents(selected, ty, value, value_span, assignment, held)?;
                Ok(ir::borrowing::Borrowing::default())
            })?;
            Ok(())
        } else {
            self.install_contents(place, ty, value, value_span, assignment, held)
        }
    }

    fn install_contents(
        &mut self,
        place: &ir::Place,
        ty: &Ty,
        value: &ir::borrowing::Borrowing,
        value_span: Span,
        assignment: Span,
        held: usize,
    ) -> Result<()> {
        self.replacement_uses(place, ty, assignment)?;
        // Destination preparation and displaced cleanup can suspend a prepared
        // RHS. Check its current exposure at installation, not just evaluation.
        // Its preparation guard is the value being validated, not an extra
        // competing owner. Keep it during cleanup and restore it for each
        // selected-address world; the readiness check itself has no effects.
        let prepared = self.active_values.split_off(held);
        let ready = self.require_ready(
            super::inputs::Operand {
                ty,
                borrowing: value,
                place: None,
                span: value_span,
            },
            ir::Passing::Take,
        );
        self.active_values.extend(prepared);
        ready?;
        // Selected borrowed writes need retained alternatives, including inactive
        // variant roles. Exact owned stores instead install only the prepared
        // value's actual roles; a moved field has no old descriptor to complete.
        if !self.owned_node(place) {
            self.complete_storage_projection(place, ty, value_span);
        }
        self.store_contents(place, &[], value, false, value_span)
    }
}
