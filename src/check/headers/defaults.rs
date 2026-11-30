//! Check a declaration-owned default without entering caller or body inference.
use crate::{
    ast::{Expr, ExprKind, Unary},
    check::inference::Numbers,
    ir::{ParameterDefault, ScalarDefault, Ty},
    source::{Diagnostic, Result},
};

pub(super) fn check(expression: &Expr, ty: &Ty) -> Result<ParameterDefault> {
    let (literal, negative) = match &expression.kind {
        ExprKind::Bool(value) if *ty == Ty::Bool => {
            return Ok(ParameterDefault::Scalar(ScalarDefault::Bool(*value)));
        }
        ExprKind::Bytes(bytes) if matches!(ty, Ty::ByteView(_)) => {
            return Ok(ParameterDefault::View(bytes.clone()));
        }
        ExprKind::Text(bytes) if matches!(ty, Ty::TextView(_)) => {
            return Ok(ParameterDefault::View(bytes.clone()));
        }
        ExprKind::Number(literal) => (Some(literal), false),
        ExprKind::Unary(Unary::Neg, operand) => match &operand.kind {
            ExprKind::Number(literal) => (Some(literal), true),
            _ => (None, false),
        },
        _ => (None, false),
    };
    if let Some(literal) = literal
        && matches!(ty, Ty::Integer(_) | Ty::Float(_))
    {
        return Numbers::scalar_default(expression.span, literal, negative, ty)
            .map(ParameterDefault::Scalar);
    }
    Err(Diagnostic::new(
        expression.span,
        "T001",
        "parameter default requires a literal of the declared scalar or static-view type",
    ))
}
