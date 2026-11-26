use super::Elaborator;
use crate::{
    ast::{self, Binary, Unary},
    ir::Ty,
    source::{Diagnostic, Result, Span},
};

impl Elaborator<'_> {
    fn equality_operand(&mut self, ty: &Ty, span: Span) -> Result<()> {
        let ty = self.resolved(ty);
        if matches!(ty, Ty::TypeVariable(_)) {
            self.pending = true;
            return Ok(());
        }
        if self.inhabited(&ty) != Some(false)
            && !matches!(
                ty,
                Ty::Bool | Ty::Integer(_) | Ty::Float(_) | Ty::NumericVariable(_)
            )
        {
            return Err(Diagnostic::new(
                span,
                "T001",
                "equality requires matching numeric or Bool operands",
            ));
        }
        Ok(())
    }

    pub(super) fn unary(
        &mut self,
        operator: Unary,
        syntax: &ast::Expr,
        expected: Option<&Ty>,
        span: Span,
        admitted: bool,
    ) -> Result<Ty> {
        if operator == Unary::Neg
            && let ast::ExprKind::Number(literal) = &syntax.kind
            && literal.kind != ast::NumberKind::Byte
        {
            if matches!(expected, Some(Ty::Integer(kind)) if !kind.signed()) {
                return Err(Diagnostic::new(
                    span,
                    "T001",
                    "unary negation requires a signed integer or float",
                ));
            }
            let ty = self.numbers.literal_source(span, literal, true)?;
            if !self.numbers.negatable(&ty) {
                return Err(Diagnostic::new(
                    span,
                    "T001",
                    "unary negation requires a signed integer or float",
                ));
            }
            // Mathematical negation is selected as one literal. Its source
            // child has a type fact, but is not independently range-checked.
            self.facts.types.insert(syntax.span, ty.clone());
            return Ok(ty);
        }
        let wanted = match operator {
            Unary::Not => Ty::Bool,
            Unary::BitNot => self.numbers.integer_variable(span),
            Unary::Neg => self.numbers.variable(span),
        };
        let inner = self.expr(syntax, Some(&wanted), true, admitted)?;
        if operator == Unary::Neg
            && self.inhabited(&inner) != Some(false)
            && !matches!(inner, Ty::TypeVariable(_))
            && !self.numbers.negatable(&inner)
        {
            return Err(Diagnostic::new(
                span,
                "T001",
                "unary negation requires a signed integer or float",
            ));
        }
        self.facts
            .operands
            .insert(span, (Some(wanted.clone()), None));
        Ok(match self.inhabited(&inner) {
            Some(false) => inner,
            None => self.deferred_result(wanted, span),
            Some(true) => wanted,
        })
    }

    fn numeric_operand(&mut self, operator: Binary, span: Span) -> Ty {
        if matches!(
            operator,
            Binary::Rem
                | Binary::BitAnd
                | Binary::BitXor
                | Binary::BitOr
                | Binary::Shl
                | Binary::Shr
        ) {
            self.numbers.integer_variable(span)
        } else {
            self.numbers.variable(span)
        }
    }

    pub(super) fn compound_assignment(
        &mut self,
        operator: Binary,
        target: &ast::Expr,
        right: &ast::Expr,
        span: Span,
        admitted: bool,
    ) -> Result<Ty> {
        let domain = self.numeric_operand(operator, span);
        let target_ty = self.expr(target, None, true, admitted)?;
        self.constrain(&target_ty, &domain, target.span)?;
        let continuing = self.inhabited(&target_ty) != Some(false);
        let right_ty = if matches!(operator, Binary::Shl | Binary::Shr) {
            self.numbers.integer_variable(right.span)
        } else if continuing {
            target_ty
        } else {
            domain
        };
        let right = self.expr(right, Some(&right_ty), true, admitted && continuing)?;
        Ok(if continuing && self.inhabited(&right) != Some(false) {
            Ty::Unit
        } else {
            Ty::Never
        })
    }

    pub(super) fn binary(
        &mut self,
        operator: Binary,
        left: &ast::Expr,
        right: &ast::Expr,
        span: Span,
        admitted: bool,
    ) -> Result<Ty> {
        let short_circuit = matches!(operator, Binary::And | Binary::Or);
        let equality = matches!(operator, Binary::Eq | Binary::Ne);
        let wanted = if equality {
            None
        } else {
            Some(if short_circuit {
                Ty::Bool
            } else {
                self.numeric_operand(operator, span)
            })
        };
        let left_ty = self.expr(left, wanted.as_ref(), true, admitted)?;
        if equality {
            self.equality_operand(&left_ty, left.span)?;
        }
        let continuing = self.inhabited(&left_ty) != Some(false);
        let right_wanted = if !continuing {
            wanted.clone()
        } else if matches!(operator, Binary::Shl | Binary::Shr) {
            Some(self.numbers.integer_variable(right.span))
        } else {
            Some(left_ty.clone())
        };
        let right_ty = self.expr(right, right_wanted.as_ref(), true, admitted && continuing)?;
        if equality {
            self.equality_operand(&right_ty, right.span)?;
        }
        self.facts.operands.insert(span, (wanted, right_wanted));
        let output = if operator.is_comparison() || short_circuit {
            Ty::Bool
        } else {
            left_ty.clone()
        };
        Ok(
            if !continuing || (!short_circuit && self.inhabited(&right_ty) == Some(false)) {
                Ty::Never
            } else if self.inhabited(&left_ty).is_none()
                || (!short_circuit && self.inhabited(&right_ty).is_none())
            {
                self.deferred_result(output, span)
            } else {
                output
            },
        )
    }
}
