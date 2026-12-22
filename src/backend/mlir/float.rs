//! Native scalar & SIMD IEEE conversions, bitcasts, and fused arithmetic.

use super::{Function, Span, Type, Value, VariantId, numeric};
use crate::checked::{BuiltinOp, CallTarget, CheckedArgument, CheckedExprKind, MathOp};

impl<'p> Function<'_, 'p> {
    pub(super) fn float_builtin(
        &mut self,
        op: &BuiltinOp,
        args: &'p [CheckedArgument],
        ty: &Type,
        _span: Span,
    ) -> Option<Value> {
        use BuiltinOp::*;
        let receiver = &args[0].value;
        let result = match op {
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

    /// Check exactness of a single lane conversion. For float->int, returns
    /// `None` as the precomputed value so `fptosi`/`fptoui` only runs once
    /// every lane is proved finite, integral, and in range (no LLVM UB).
    fn exact_lane_check(
        &mut self,
        value: &Value,
        src: &Type,
        dest: &Type,
        already_integral: bool,
    ) -> (Value, Option<Value>) {
        let src_float = matches!(src, Type::F32 | Type::F64);
        let dest_float = matches!(dest, Type::F32 | Type::F64);
        match (src_float, dest_float) {
            (false, false) => {
                let wide = self.extend(value, "i128", numeric::signed(src));
                let (min, max) = dest.integer_bounds().unwrap();
                let min = self.int("i128", min);
                let max = self.int("i128", max);
                let above = self.icmp("sge", &wide, &min);
                let below = self.icmp("sle", &wide, &max);
                let valid = self.op("and", &above, &below);
                let dst_ir = self.ty(dest);
                let converted = self.cast("trunc", &wide, &dst_ir);
                (valid, Some(converted))
            }
            (false, true) => {
                let signed = numeric::signed(src);
                let dst_ir = self.ty(dest);
                let converted = self.cast(if signed { "sitofp" } else { "uitofp" }, value, &dst_ir);
                let back = self.cast(if signed { "fptosi" } else { "fptoui" }, &converted, "i128");
                let wide = self.extend(value, "i128", signed);
                let valid = self.icmp("eq", &back, &wide);
                (valid, Some(converted))
            }
            (true, true) => {
                let dst_ir = self.ty(dest);
                let converted = if src == dest {
                    value.clone()
                } else if *src == Type::F32 {
                    self.cast("fpext", value, &dst_ir)
                } else {
                    self.cast("fptrunc", value, &dst_ir)
                };
                let back = if src == dest {
                    converted.clone()
                } else if *src == Type::F32 {
                    self.cast("fptrunc", &converted, &self.ty(src))
                } else {
                    self.cast("fpext", &converted, &self.ty(src))
                };
                let valid = self.fcmp("oeq", &back, value);
                (valid, Some(converted))
            }
            (true, false) => {
                let fir = self.ty(src);
                let (min, max) = dest.integer_bounds().unwrap();
                let min_bound = self.float_const(&fir, min as f64);
                let upper = self.float_const(&fir, (max + 1) as f64);
                let above = self.fcmp("oge", value, &min_bound);
                let below = self.fcmp("olt", value, &upper);
                let in_range = self.op("and", &above, &below);
                let valid = if already_integral {
                    in_range
                } else {
                    let truncated = self.value(
                        &fir,
                        format_args!("\"llvm.intr.trunc\"({}) : ({fir}) -> {fir}", value.name),
                    );
                    let integral = self.fcmp("oeq", value, &truncated);
                    self.op("and", &in_range, &integral)
                };
                (valid, None)
            }
        }
    }

    fn float_to_int_in_range(&mut self, value: &Value, dest: &Type) -> Value {
        let dst_ir = self.ty(dest);
        let op = if numeric::signed(dest) {
            "fptosi"
        } else {
            "fptoui"
        };
        self.cast(op, value, &dst_ir)
    }

    pub(super) fn exact_conversion(
        &mut self,
        receiver: &'p crate::checked::CheckedExpr,
        input: &Value,
        ty: &Type,
    ) -> Value {
        let Type::Result { ok, err } = ty else {
            unreachable!("exact conversion returns Result")
        };
        let already_integral = matches!(
            &receiver.kind,
            CheckedExprKind::Call(
                CallTarget::Builtin(BuiltinOp::Math(
                    MathOp::Trunc | MathOp::Floor | MathOp::Ceil | MathOp::Round
                )),
                _
            )
        );
        let result_ir = self.ty(ty);
        if let Type::Simd(dest_elem, n) = ok.as_ref() {
            let Type::Simd(src_elem, _) = &receiver.ty else {
                unreachable!("SIMD exact input")
            };
            let lanes = n.array_length() as usize;
            let src_ir = self.ty(src_elem);
            let ok_ir = self.ty(ok);
            let mut src_lanes = Vec::with_capacity(lanes);
            let mut precomputed = Vec::with_capacity(lanes);
            let mut all_valid = self.int("i1", 1);
            for i in 0..lanes {
                let lane = self.extract(input, i, &src_ir);
                let (valid, conv) =
                    self.exact_lane_check(&lane, src_elem, dest_elem, already_integral);
                all_valid = self.op("and", &all_valid, &valid);
                src_lanes.push(lane);
                precomputed.push(conv);
            }
            self.choose(
                &all_valid,
                &result_ir,
                |this| {
                    let mut out = this.zero(&ok_ir);
                    for i in 0..lanes {
                        let lane = precomputed[i].clone().unwrap_or_else(|| {
                            this.float_to_int_in_range(&src_lanes[i], dest_elem)
                        });
                        out = this.insert(&out, i, &lane);
                    }
                    Some(this.sum(ty, VariantId::Ok, &[(0, out)]))
                },
                |this| {
                    let error = this.sum(err, VariantId::None, &[]);
                    Some(this.sum(ty, VariantId::Err, &[(0, error)]))
                },
            )
            .unwrap()
        } else {
            let (valid, precomputed) =
                self.exact_lane_check(input, &receiver.ty, ok, already_integral);
            self.choose(
                &valid,
                &result_ir,
                |this| {
                    let converted = precomputed
                        .clone()
                        .unwrap_or_else(|| this.float_to_int_in_range(input, ok));
                    Some(this.sum(ty, VariantId::Ok, &[(0, converted)]))
                },
                |this| {
                    let error = this.sum(err, VariantId::None, &[]);
                    Some(this.sum(ty, VariantId::Err, &[(0, error)]))
                },
            )
            .unwrap()
        }
    }
}
