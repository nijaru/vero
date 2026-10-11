use super::FunctionChecker;
use crate::ir::{ArgumentAdjustment, Expr, Passing, Ty, loans::Access};
use crate::source::{Result, Span};

impl FunctionChecker<'_> {
    pub(super) fn adjust_argument(
        &mut self,
        value: Expr,
        expected: &Ty,
        passing: Passing,
        span: Span,
    ) -> Result<Expr> {
        self.adjust_declared_argument(
            value,
            expected,
            passing,
            ArgumentAdjustment::Reference,
            span,
        )
    }

    pub(super) fn adjust_declared_argument(
        &mut self,
        mut value: Expr,
        expected: &Ty,
        passing: Passing,
        adjustment: ArgumentAdjustment,
        span: Span,
    ) -> Result<Expr> {
        if !self.program.inhabited(&value.ty) {
            return Ok(value);
        }
        // Follow only excess descriptor shells. Dereferencing preserves every
        // read-only clamp; origins and referent types are checked afterward.
        while value.ty.reference_depth() > expected.reference_depth() {
            value = self.dereference(value, span, false)?;
        }
        if adjustment == ArgumentAdjustment::Value {
            return Ok(value);
        }
        let Ty::Reference { access, .. } = expected else {
            return Ok(value);
        };
        if passing == Passing::Exclusive {
            // Slot mutation requires the original descriptor storage, not a
            // temporary descriptor or access to its referent instead.
            return Ok(value);
        }
        let descriptor = value.ty.reference_depth() == expected.reference_depth();
        if *access == Access::Shared {
            if descriptor
                && matches!(
                    value.ty,
                    Ty::Reference {
                        access: Access::Shared,
                        ..
                    }
                )
            {
                return Ok(value);
            }
            if descriptor {
                value = self.dereference(value, span, false)?;
            }
            return self.borrow_argument(value, false, span);
        }
        if passing != Passing::Take {
            // Reading an exclusive descriptor never grants exclusive access.
            return Ok(value);
        }
        if descriptor {
            if value.is_value() {
                // Fresh descriptors and explicit moves transfer directly.
                return Ok(value);
            }
            value = self.dereference(value, span, false)?;
        }
        self.borrow_argument(value, true, span)
    }
}
