//! A stage prepares its input in the enclosing expression region, not at
//! the receiving call's written argument position.
use super::{
    FunctionChecker,
    preparation::{CallOperand, Preparation},
};
use crate::{
    ast,
    ir::{Expr, ExprKind, OperandStorage, PreparedOperand, Ty},
    source::{Diagnostic, Result, Span},
};

pub(super) struct Staged {
    pub value: CallOperand,
    pub preparation: Option<usize>,
}

impl FunctionChecker<'_> {
    pub(super) fn prepare_written_argument(
        &mut self,
        syntax: &ast::Expr,
        staged_preparations: &mut Vec<usize>,
    ) -> Result<(CallOperand, bool)> {
        if let Some(input) = self.pipe_inputs.remove(&syntax.span) {
            staged_preparations.extend(input.preparation);
            Ok((input.value, true))
        } else {
            Ok((self.prepare_call_argument(syntax)?, false))
        }
    }

    pub(super) fn deliver_staged_arguments(&mut self, preparations: Vec<usize>) {
        for index in preparations {
            assert!(matches!(
                self.active_arguments[index],
                Preparation::Actual { .. }
            ));
            self.active_arguments[index] = Preparation::Delivered;
        }
    }

    pub(super) fn pipe(
        &mut self,
        input: &ast::Expr,
        stage: &ast::Expr,
        slot: Span,
        expected: Option<&Ty>,
        (reading, required): (bool, bool),
        span: Span,
    ) -> Result<Expr> {
        let base = self.active_arguments.len();
        let reference = |value: &Expr, integer| Expr {
            ty: value.ty.clone(),
            kind: ExprKind::PipeInput { slot, integer },
            span: value.span,
            place: value.place.clone(),
            temporary: value.temporary,
            borrowing: value.borrowing.clone(),
            case_targets: value.case_targets.clone(),
        };
        let (operand, staged) = match self.prepare_call_argument(input)? {
            CallOperand::Value(value) => {
                let value = self.own_argument(*value)?;
                assert!(self.active_arguments.len() <= base + 1);
                let integer = self.inference.known_integer_literal(&value);
                let staged = Staged {
                    value: CallOperand::Value(Box::new(reference(&value, integer))),
                    preparation: (self.active_arguments.len() > base).then_some(base),
                };
                (
                    PreparedOperand {
                        value,
                        storage: OperandStorage::Owned,
                    },
                    staged,
                )
            }
            CallOperand::Reserved(index) => {
                let Preparation::Reservation(pending) = &mut self.active_arguments[index] else {
                    unreachable!("new pipe reservation")
                };
                let address = reference(&pending.address, None);
                let address = std::mem::replace(&mut pending.address, Box::new(address));
                let ty = pending.ty.clone();
                let site = pending.span;
                let adjusted = pending.adjusted;
                let operand = PreparedOperand {
                    value: self.expression(ty, ExprKind::Borrow(address), site),
                    storage: OperandStorage::ReservedReference { adjusted },
                };
                (
                    operand,
                    Staged {
                        value: CallOperand::Reserved(index),
                        preparation: None,
                    },
                )
            }
        };
        assert!(self.pipe_inputs.insert(slot, staged).is_none());
        let isolated = (!self.program.inhabited(&operand.value.ty)).then(|| self.hypothetical());
        self.capabilities.forget_expression(stage.span);
        let mut stage = self.expr_context(stage, expected, reading, required)?;
        if self.pipe_inputs.remove(&slot).is_some() {
            return Err(Diagnostic::new(
                slot,
                "T010",
                "this argument has no selected call parameter for the pipe input",
            ));
        }
        if let Some(scope) = isolated {
            self.finish_hypothetical_operands(scope, [&mut stage], span)?;
            self.active_arguments.truncate(base);
            return Ok(operand.value);
        }
        self.active_arguments.truncate(base);
        let mut result = self.expression(stage.ty.clone(), ExprKind::Unit, span);
        result.borrowing = stage.borrowing.clone();
        result.temporary = stage.temporary;
        result.place.clone_from(&stage.place);
        result.case_targets.clone_from(&stage.case_targets);
        result.kind = ExprKind::Pipe {
            input: Box::new(operand),
            slot,
            stage: Box::new(stage),
        };
        Ok(result)
    }
}
