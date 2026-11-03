use super::FunctionChecker;
use crate::{
    ast::{self, Binary, Unary},
    ir::{Expr, ExprKind, OperandStorage, PreparedOperand, Ty},
    source::{Result, Span},
};

impl FunctionChecker<'_> {
    pub(super) fn numeric_literal(&self, span: Span) -> Expr {
        // The lexical graph has already selected and range-checked the bits.
        // Draft canonicalization publishes them; it never defaults again.
        self.expression(self.typing.ty(span).clone(), ExprKind::NumericLiteral, span)
    }

    pub(super) fn unary(
        &mut self,
        operator: Unary,
        syntax: &ast::Expr,
        span: Span,
    ) -> Result<Expr> {
        if operator == Unary::Neg
            && matches!(&syntax.kind, ast::ExprKind::Number(literal) if literal.kind != ast::NumberKind::Byte)
        {
            return Ok(self.numeric_literal(span));
        }
        let (wanted, _) = self.typing.operands(span).clone();
        let inner = self.expr(syntax, wanted.as_ref())?;
        Ok(if !self.program.inhabited(&inner.ty) {
            inner
        } else {
            self.expression(
                self.typing.ty(span).clone(),
                ExprKind::Unary(operator, Box::new(inner)),
                span,
            )
        })
    }

    pub(super) fn binary(
        &mut self,
        operator: Binary,
        left: &ast::Expr,
        right: &ast::Expr,
        span: Span,
    ) -> Result<Expr> {
        let short_circuit = matches!(operator, Binary::And | Binary::Or);
        let (wanted, right_wanted) = self.typing.operands(span).clone();
        let boundary =
            "operand temporaries are destroyed before the next operand or short-circuit result";
        let left = if short_circuit {
            self.check_bool_region(left, boundary)?
        } else {
            self.expr(left, wanted.as_ref())?
        };
        if !self.program.inhabited(&left.ty) {
            let scope = self.hypothetical();
            let mut right = if short_circuit {
                self.check_bool_region(right, boundary)?
            } else {
                self.expr(right, right_wanted.as_ref())?
            };
            self.finish_hypothetical_operands(scope, std::iter::once(&mut right), span)?;
            return Ok(left);
        }
        let before = short_circuit.then(|| self.snapshot());
        let right = if short_circuit {
            self.check_bool_region(right, boundary)?
        } else {
            self.expr(right, right_wanted.as_ref())?
        };
        if let Some(before) = before {
            let after = self.snapshot();
            let mut paths = vec![before.clone()];
            if self.program.inhabited(&right.ty) {
                paths.push(after);
            }
            self.join(&before, &paths, span, &[], None);
        }
        Ok(if !self.program.inhabited(&right.ty) && !short_circuit {
            let left = self.acquisition(left, ExprKind::Copy);
            self.expression(
                Ty::Never,
                ExprKind::Sequence {
                    prefix: vec![PreparedOperand {
                        value: left,
                        storage: OperandStorage::Owned,
                    }],
                    terminal: Box::new(right),
                },
                span,
            )
        } else {
            self.expression(
                self.typing.ty(span).clone(),
                ExprKind::Binary(operator, Box::new(left), Box::new(right)),
                span,
            )
        })
    }
}
