use super::FunctionChecker;
use crate::{
    ast::{self, Binary, Unary},
    ir::{Expr, ExprKind, Passing, Ty},
    source::{Diagnostic, Result, Span},
};

impl FunctionChecker<'_> {
    fn equality_operand(&self, value: &Expr) -> Result<()> {
        if self.program.inhabited(&value.ty) && !matches!(value.ty, Ty::Bool | Ty::I64) {
            return Err(Diagnostic::new(
                value.span,
                "T001",
                "equality requires matching I64 or Bool operands",
            ));
        }
        Ok(())
    }

    pub(super) fn unary(
        &mut self,
        operator: Unary,
        syntax: &ast::Expr,
        span: Span,
    ) -> Result<Expr> {
        let wanted = if operator == Unary::Not {
            Ty::Bool
        } else {
            Ty::I64
        };
        let inner = self.expr(syntax, Some(&wanted))?;
        Ok(if !self.program.inhabited(&inner.ty) {
            inner
        } else {
            self.expression(wanted, ExprKind::Unary(operator, Box::new(inner)), span)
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
        let equality = matches!(operator, Binary::Eq | Binary::Ne);
        let wanted = if equality {
            None
        } else {
            Some(if short_circuit { Ty::Bool } else { Ty::I64 })
        };
        let left = self.expr(left, wanted.as_ref())?;
        if equality {
            self.equality_operand(&left)?;
        }
        if !self.program.inhabited(&left.ty) {
            let scope = self.hypothetical();
            let mut right = self.expr(right, wanted.as_ref())?;
            if equality {
                self.equality_operand(&right)?;
            }
            self.finish_hypothetical_operands(scope, std::iter::once(&mut right), span)?;
            return Ok(left);
        }
        let before = short_circuit.then(|| self.snapshot());
        let mut right = self.expr(right, Some(&left.ty))?;
        if let Some(before) = before {
            right = self.own(right)?;
            let after = self.snapshot();
            let mut paths = vec![before.clone()];
            if self.program.inhabited(&right.ty) {
                paths.push(after);
            }
            self.join(&before, &paths, span, &[]);
        }
        let ty = if operator.is_comparison() || short_circuit {
            Ty::Bool
        } else {
            Ty::I64
        };
        Ok(if !self.program.inhabited(&right.ty) && !short_circuit {
            self.expression(
                Ty::Never,
                ExprKind::Sequence {
                    prefix: vec![left],
                    passes: vec![Passing::ReadCopy],
                    terminal: Box::new(right),
                },
                span,
            )
        } else {
            self.expression(
                ty,
                ExprKind::Binary(operator, Box::new(left), Box::new(right)),
                span,
            )
        })
    }
}
