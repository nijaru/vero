use super::{FunctionChecker, inputs::Operand, preparation::CallOperand};
use crate::{
    ast,
    ir::{self, Expr, ExprKind, OperandStorage, PreparedOperand, Ty},
    source::{Diagnostic, Result, Span},
};

impl FunctionChecker<'_> {
    pub(super) fn compound_assignment(
        &mut self,
        operator: ast::Binary,
        target: &ast::Expr,
        value: &ast::Expr,
        span: Span,
    ) -> Result<Expr> {
        let address = self.expr_access(target, None, false)?;
        if !self.program.inhabited(&address.ty) {
            let scope = self.hypothetical();
            let mut value = self.expr(value, None)?;
            self.finish_hypothetical_operands(scope, std::iter::once(&mut value), span)?;
            return Ok(address);
        }

        // The primitive in-place operation uses the ordinary call lifecycle:
        // reserve the selected address, acquire the RHS, then activate once.
        let base = self.active_arguments.len();
        let target = self.reserve_call_address(address, target.span, false)?;
        let value = self.expr(value, None)?;
        let value = self.own_argument(value)?;
        let continuing = self.program.inhabited(&value.ty);
        let mut args =
            self.unpack_call_operands(base, vec![target, CallOperand::Value(Box::new(value))]);
        if continuing {
            self.activate_call_operands(&mut args)?;
            self.validate_inference(span)?;
        }
        self.active_arguments.truncate(base);
        Ok(self.invocation(
            ir::Call::Builtin(ir::Builtin::PrimitiveAssign(operator)),
            args,
            Ty::Unit,
            span,
        ))
    }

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
        self.check_drop_descriptor_write(place, &target.ty, target.span)?;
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
        self.replace_contents(place, &target.ty, (&value).into(), span, held)?;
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
        value: Operand<'_>,
        assignment: Span,
        held: usize,
    ) -> Result<()> {
        if let Some(choices) = self.address_choices(place) {
            self.selected_address_effects(choices, assignment, |checker, selected| {
                checker.install_contents(selected, ty, value, assignment, held)?;
                Ok(ir::borrowing::Borrowing::default())
            })?;
            Ok(())
        } else {
            self.install_contents(place, ty, value, assignment, held)
        }
    }

    fn install_contents(
        &mut self,
        place: &ir::Place,
        ty: &Ty,
        value: Operand<'_>,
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
        let ready = self.require_ready(value, ir::Passing::Take);
        self.active_values.extend(prepared);
        ready?;
        // Selected borrowed writes need retained alternatives, including inactive
        // variant roles. Exact owned stores instead install only the prepared
        // value's actual roles; a moved field has no old descriptor to complete.
        if !self.owned_node(place) {
            self.complete_storage_projection(place, ty, value.span);
        }
        self.store_contents(place, &[], value.borrowing, false, value.span)
    }
}
