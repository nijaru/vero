use super::{FunctionChecker, preparation::CallOperand};
use crate::ir::{Expr, Ty, loans::Access};
use crate::source::{Result, Span};

impl FunctionChecker<'_> {
    // Dot receivers alone may elaborate a borrow or follow descriptor shells.
    // Ordinary arguments arrive with their explicitly written value/type.
    pub(super) fn prepare_receiver(
        &mut self,
        mut value: Expr,
        expected: &Ty,
        span: Span,
    ) -> Result<CallOperand> {
        if !self.program.inhabited(&value.ty) {
            return Ok(CallOperand::Value(Box::new(value)));
        }
        while value.ty.reference_depth() > expected.reference_depth() {
            value = self.dereference(value, span, false)?;
        }
        let Ty::Reference { access, .. } = expected else {
            return Ok(CallOperand::Value(Box::new(value)));
        };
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
                return Ok(CallOperand::Value(Box::new(value)));
            }
            if descriptor {
                value = self.dereference(value, span, false)?;
            }
            return Ok(CallOperand::Value(Box::new(
                self.borrow_argument(value, false, span)?,
            )));
        }
        if descriptor {
            if value.is_value() {
                // Fresh descriptors and explicit moves are actual owned values.
                return Ok(CallOperand::Value(Box::new(value)));
            }
            value = self.dereference(value, span, false)?;
        }
        self.reserve_call_address(value, span, true)
    }
}
