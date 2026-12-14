//! Native scalar IEEE conversions and fused arithmetic.

use super::{Function, Span, Type, Value, VariantId, numeric};
use crate::checked::{BuiltinOp, CheckedArgument};

impl<'p> Function<'_, 'p> {
    pub(super) fn float_builtin(
        &mut self,
        op: &BuiltinOp,
        args: &'p [CheckedArgument],
        ty: &Type,
        span: Span,
    ) -> Option<Value> {
        use BuiltinOp::*;
        let receiver = &args[0].value;
        let result = match op {
            RoundFrom { target } => {
                let value = self.expr(receiver)?;
                let ir = self.ty(target);
                match &receiver.ty {
                    Type::F32 | Type::F64 => {
                        if receiver.ty == *target {
                            value
                        } else if receiver.ty == Type::F32 {
                            self.cast("fpext", &value, &ir)
                        } else {
                            // Overflow to infinity is permitted rounding.
                            self.cast("fptrunc", &value, &ir)
                        }
                    }
                    _ => {
                        let signed = numeric::signed(&receiver.ty);
                        self.cast(if signed { "sitofp" } else { "uitofp" }, &value, &ir)
                    }
                }
            }
            FloatTryFrom { target } => {
                let value = self.expr(receiver)?;
                let ir = self.ty(target);
                let (converted, valid) = match &receiver.ty {
                    Type::F32 | Type::F64 => {
                        let converted = if receiver.ty == *target {
                            value.clone()
                        } else if receiver.ty == Type::F32 {
                            self.cast("fpext", &value, &ir)
                        } else {
                            self.cast("fptrunc", &value, &ir)
                        };
                        // Exactness round-trips back to the source width: NaN
                        // fails, infinities and signed zeros keep their value
                        // and sign, and precision loss or overflow makes the
                        // operands differ.
                        let back = if receiver.ty == *target {
                            converted.clone()
                        } else if receiver.ty == Type::F32 {
                            self.cast("fptrunc", &converted, &self.ty(&receiver.ty))
                        } else {
                            self.cast("fpext", &converted, &self.ty(&receiver.ty))
                        };
                        let valid = self.fcmp("oeq", &back, &value);
                        (converted, valid)
                    }
                    _ => {
                        // An integer source is exact only when the converted float
                        // converts back to the same integer.
                        let signed = numeric::signed(&receiver.ty);
                        let converted =
                            self.cast(if signed { "sitofp" } else { "uitofp" }, &value, &ir);
                        let back =
                            self.cast(if signed { "fptosi" } else { "fptoui" }, &converted, "i128");
                        let wide = self.extend(&value, "i128", signed);
                        let valid = self.icmp("eq", &back, &wide);
                        (converted, valid)
                    }
                };
                return self.checked_builtin(
                    &valid,
                    true,
                    ty,
                    span,
                    "float conversion is not exact",
                    |_, _| converted,
                );
            }
            FloatToIntExact { target } => {
                let value = self.expr(receiver)?;
                let fir = self.ty(&receiver.ty);
                let (min, max) = target.integer_bounds().unwrap();
                let Type::Result { ok, err } = ty else {
                    unreachable!("exact float conversion")
                };
                // Exact conversion checks the original range first, then the
                // fractional part; NaN and infinities fail the comparisons.
                let min_bound = self.float_const(&fir, min as f64);
                let upper = self.float_const(&fir, (max + 1) as f64);
                let above = if min < 0 {
                    let below_min = self.float_const(&fir, (min as f64) - 1.0);
                    let a = self.fcmp("ogt", &value, &below_min);
                    let b = self.fcmp("oge", &value, &min_bound);
                    self.op("or", &a, &b)
                } else {
                    let negative_one = self.float_const(&fir, -1.0);
                    self.fcmp("ogt", &value, &negative_one)
                };
                let below = self.fcmp("olt", &value, &upper);
                let in_range = self.op("and", &above, &below);
                let ir = self.ty(ty);
                return self.choose(
                    &in_range,
                    &ir,
                    |this| {
                        // In range, so truncation toward zero is well defined.
                        let truncated = this.cast("fptosi", &value, "i128");
                        let wide = this.cast("sitofp", &truncated, "f64");
                        let source = if fir == "f64" {
                            value.clone()
                        } else {
                            this.cast("fpext", &value, "f64")
                        };
                        let integral = this.fcmp("oeq", &source, &wide);
                        this.choose(
                            &integral,
                            &ir,
                            |this| {
                                let ir = this.ty(ok);
                                let converted = this.cast("trunc", &truncated, &ir);
                                Some(this.sum(ty, VariantId::Ok, &[(0, converted)]))
                            },
                            |this| {
                                let error = this.sum(err, VariantId::None, &[]);
                                Some(this.sum(ty, VariantId::Err, &[(0, error)]))
                            },
                        )
                    },
                    |this| {
                        let error = this.sum(err, VariantId::None, &[]);
                        Some(this.sum(ty, VariantId::Err, &[(0, error)]))
                    },
                );
            }
            TruncFromFloat { target, fallible } => {
                let value = self.expr(receiver)?;
                let fir = self.ty(&receiver.ty);
                let (min, max) = target.integer_bounds().unwrap();
                // Truncation stays in range exactly when the source exceeds the
                // floor of the minimum (or -1 for unsigned targets) and stays
                // below the next integer above the maximum; NaN and infinities
                // fail these comparisons.
                let min_bound = self.float_const(&fir, min as f64);
                let upper = self.float_const(&fir, (max + 1) as f64);
                let above = if min < 0 {
                    let below_min = self.float_const(&fir, (min as f64) - 1.0);
                    let a = self.fcmp("ogt", &value, &below_min);
                    let b = self.fcmp("oge", &value, &min_bound);
                    self.op("or", &a, &b)
                } else {
                    let negative_one = self.float_const(&fir, -1.0);
                    self.fcmp("ogt", &value, &negative_one)
                };
                let below = self.fcmp("olt", &value, &upper);
                let valid = self.op("and", &above, &below);
                return self.checked_builtin(
                    &valid,
                    *fallible,
                    ty,
                    span,
                    "float to integer conversion out of range",
                    |this, ok| {
                        // In range, so truncation toward zero is well defined.
                        let truncated = this.cast("fptosi", &value, "i128");
                        let ir = this.ty(ok);
                        this.cast("trunc", &truncated, &ir)
                    },
                );
            }
            ToBits | FromBits => {
                let value = self.expr(receiver)?;
                self.cast("bitcast", &value, &self.ty(ty))
            }
            MulAdd => {
                let values = self.intrinsic_operands(args)?;
                let [a, b, c] = values.as_slice() else {
                    unreachable!()
                };
                self.value(
                    &a.ir,
                    format_args!(
                        "\"llvm.intr.fma\"({}, {}, {}) : ({}, {}, {}) -> {}",
                        a.name, b.name, c.name, a.ir, b.ir, c.ir, a.ir
                    ),
                )
            }
            _ => unreachable!("checked floating-point operation"),
        };
        Some(result)
    }
}
