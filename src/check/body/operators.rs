use super::FunctionChecker;
use crate::{
    ast::{self, Binary, Unary},
    ir::{ArithmeticPolicy, Builtin, Expr, ExprKind, IntegerOperation, Passing, Ty},
    source::{Diagnostic, Result, Span},
};

impl FunctionChecker<'_> {
    pub(super) fn integer_method(name: &str) -> Option<Builtin> {
        if let Some(operation) = match name {
            "rotate_left" => Some(IntegerOperation::RotateLeft),
            "rotate_right" => Some(IntegerOperation::RotateRight),
            _ => None,
        } {
            return Some(Builtin::Integer {
                operation,
                policy: ArithmeticPolicy::Wrapping,
            });
        }
        let (policy, operation) = if let Some(operation) = name.strip_prefix("try_") {
            (ArithmeticPolicy::Try, operation)
        } else if let Some(operation) = name.strip_prefix("wrapping_") {
            (ArithmeticPolicy::Wrapping, operation)
        } else {
            (
                ArithmeticPolicy::Saturating,
                name.strip_prefix("saturating_")?,
            )
        };
        let operation = match operation {
            "add" => IntegerOperation::Add,
            "sub" => IntegerOperation::Sub,
            "mul" => IntegerOperation::Mul,
            "div" => IntegerOperation::Div,
            "neg" => IntegerOperation::Neg,
            "rem" if policy == ArithmeticPolicy::Try => IntegerOperation::Rem,
            "shl" if policy != ArithmeticPolicy::Saturating => IntegerOperation::Shl,
            "shr" if policy != ArithmeticPolicy::Saturating => IntegerOperation::Shr,
            _ => return None,
        };
        Some(Builtin::Integer { operation, policy })
    }

    pub(super) fn integer_literal(
        &mut self,
        literal: &ast::IntegerLiteral,
        negative: bool,
        span: Span,
    ) -> Result<Expr> {
        // Keep mathematical values until all same-function uses constrain
        // their type. Literal magnitudes must not bias integer defaulting.
        let magnitude = literal
            .digits
            .chars()
            .filter(|&digit| digit != '_')
            .try_fold(0_u64, |value, digit| {
                value
                    .checked_mul(u64::from(literal.radix))?
                    .checked_add(u64::from(
                        digit
                            .to_digit(literal.radix)
                            .expect("validated integer digit"),
                    ))
            });
        let literal = crate::ir::IntegerLiteral {
            magnitude,
            negative,
        };
        let ty = self.inference.integer_literal(span, literal);
        Ok(self.expression(ty, ExprKind::IntegerLiteral(literal), span))
    }

    fn equality_operand(&self, value: &Expr) -> Result<()> {
        if self.program.inhabited(&value.ty)
            && !matches!(
                self.inference.ty(&value.ty),
                Ty::Bool | Ty::Integer(_) | Ty::IntegerVariable(_)
            )
        {
            return Err(Diagnostic::new(
                value.span,
                "T001",
                "equality requires matching integer or Bool operands",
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
        if operator == Unary::Neg
            && let ast::ExprKind::Int(literal) = &syntax.kind
            && !literal.negative
        {
            return self.integer_literal(literal, true, span);
        }
        let wanted = if operator == Unary::Not {
            Ty::Bool
        } else {
            self.inference.integer_variable(span)
        };
        let inner = self.expr(syntax, Some(&wanted))?;
        if operator == Unary::Neg
            && self.program.inhabited(&inner.ty)
            && !self.inference.signed_integer(&inner.ty)
        {
            return Err(Diagnostic::new(
                span,
                "T001",
                "unary negation requires a signed integer",
            ));
        }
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
            Some(if short_circuit {
                Ty::Bool
            } else {
                self.inference.integer_variable(span)
            })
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
        let count_ty;
        let right_ty = if matches!(operator, Binary::Shl | Binary::Shr) {
            count_ty = self.inference.integer_variable(right.span);
            &count_ty
        } else {
            &left.ty
        };
        let mut right = self.expr(right, Some(right_ty))?;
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
            left.ty.clone()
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
