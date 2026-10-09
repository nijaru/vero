use super::FunctionChecker;
use crate::check::methods::owner;
use crate::ir::{Expr, ExprKind, Passing, Ty, loans::Access};
use crate::source::{Diagnostic, Result, Span};

impl FunctionChecker<'_> {
    pub(super) fn adjust_receiver(
        &mut self,
        mut value: Expr,
        expected: &Ty,
        passing: Passing,
        span: Span,
    ) -> Result<Expr> {
        if !self.program.inhabited(&value.ty) {
            return Ok(value);
        }
        let Ty::Reference {
            access, referent, ..
        } = expected
        else {
            while matches!(value.ty, Ty::Reference { .. }) {
                value = self.dereference(value, span, false)?;
            }
            if passing == Passing::Take && value.place.is_some() {
                return Err(Diagnostic::new(
                    span,
                    "B001",
                    "taking an existing receiver requires move",
                ));
            }
            return Ok(value);
        };
        // Find the descriptor immediately above the implementing nominal,
        // retaining each read-only clamp along deeper reference routes.
        while let Ty::Reference {
            referent: inner, ..
        } = &value.ty
        {
            if owner(inner) == owner(referent) {
                break;
            }
            value = self.dereference(value, span, false)?;
        }
        if *access == Access::Shared {
            if matches!(
                &value.ty,
                Ty::Reference {
                    access: Access::Shared,
                    ..
                }
            ) {
                return Ok(value);
            }
            if matches!(value.ty, Ty::Reference { .. }) {
                value = self.dereference(value, span, false)?;
            }
            return self.borrow_value(value, false, span);
        }
        if passing != Passing::Take {
            // Read/exclusive slot contracts require an existing descriptor.
            // In particular, mut self cannot receive an invented writable slot.
            return Ok(value);
        }
        if matches!(value.kind, ExprKind::Move(_)) {
            return Ok(value);
        }
        if matches!(value.ty, Ty::Reference { .. }) {
            value = self.dereference(value, span, false)?;
        }
        self.borrow_value(value, true, span)
    }
}
