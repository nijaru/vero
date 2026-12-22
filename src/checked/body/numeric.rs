//! Resolve scalar floating-point conversions before lowering.

use super::*;

impl Body<'_, '_> {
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
