//! Resolve scalar floating-point conversions before lowering.

use super::*;

impl Body<'_, '_> {
    /// `T.round_from(value)` for a float destination `T`: nearest rounding from
    /// an int or float source. Unconstrained literals keep their default type.
    pub(super) fn float_round_from(
        &mut self,
        target: Type,
        args: &[&ast::Expr],
        span: Span,
    ) -> Result<(Type, C)> {
        let [arg] = args else {
            return Err(invalid(span, "round_from requires one operand"));
        };
        let argument = self.argument(arg, 0, ParamIntent::Read, None)?;
        if !is_number(&argument.value.ty) {
            return Err(invalid(span, "round_from requires numeric operands"));
        }
        Ok((
            target.clone(),
            C::Call(
                CallTarget::Builtin(BuiltinOp::RoundFrom { target }),
                vec![argument],
            ),
        ))
    }

    /// `T.try_from(value)` for a float destination `T`: exact conversion only.
    pub(super) fn float_try_from(
        &mut self,
        target: Type,
        args: &[&ast::Expr],
        span: Span,
    ) -> Result<(Type, C)> {
        let [arg] = args else {
            return Err(invalid(span, "try_from requires one operand"));
        };
        let argument = self.argument(arg, 0, ParamIntent::Read, None)?;
        if !is_number(&argument.value.ty) {
            return Err(invalid(span, "try_from requires numeric operands"));
        }
        let ty = Type::result(target.clone(), Type::NumericError);
        Ok((
            ty,
            C::Call(
                CallTarget::Builtin(BuiltinOp::FloatTryFrom { target }),
                vec![argument],
            ),
        ))
    }

    /// `T.from_trunc(value)` and `T.try_from_trunc(value)` for an integer
    /// destination `T`: truncate the float source, then apply finite/range checks.
    pub(super) fn trunc_from_float(
        &mut self,
        target: Type,
        fallible: bool,
        args: &[&ast::Expr],
        span: Span,
    ) -> Result<(Type, C)> {
        let [arg] = args else {
            return Err(invalid(span, "from_trunc requires one operand"));
        };
        let argument = self.argument(arg, 0, ParamIntent::Read, None)?;
        if !matches!(argument.value.ty, Type::F32 | Type::F64) {
            return Err(invalid(
                span,
                "from_trunc and try_from_trunc require float operands",
            ));
        }
        let ty = if fallible {
            Type::result(target.clone(), Type::NumericError)
        } else {
            target.clone()
        };
        Ok((
            ty,
            C::Call(
                CallTarget::Builtin(BuiltinOp::TruncFromFloat { target, fallible }),
                vec![argument],
            ),
        ))
    }

    /// `T.from_bits(value)` for a float destination `T`: reinterpret the exact
    /// bits of a matching unsigned integer.
    pub(super) fn float_from_bits(
        &mut self,
        target: Type,
        args: &[&ast::Expr],
        span: Span,
    ) -> Result<(Type, C)> {
        let [arg] = args else {
            return Err(invalid(span, "from_bits requires one operand"));
        };
        let width = if target == Type::F32 {
            Type::U32
        } else {
            Type::U64
        };
        let argument = self.argument(arg, 0, ParamIntent::Read, Some(&width))?;
        Ok((
            target.clone(),
            C::Call(CallTarget::Builtin(BuiltinOp::FromBits), vec![argument]),
        ))
    }
}
