use super::*;
use crate::checked::{IntegerOp, MathOp};

impl FnEmitter<'_, '_> {
    pub(super) fn intrinsic(
        &mut self,
        bb: usize,
        name: &str,
        values: &[LlvmVal],
        ret: LlvmType,
    ) -> LlvmVal {
        fn suffix(ty: &LlvmType) -> String {
            match ty {
                LlvmType::Float => "f32".into(),
                LlvmType::Double => "f64".into(),
                LlvmType::Vector(n, elem) => format!("v{n}{}", suffix(elem)),
                t => t.to_string(),
            }
        }
        let suffix = suffix(&values[0].ty);
        let symbol = format!("llvm.{name}.{suffix}");
        self.module.llvm.declare(
            symbol.clone(),
            ret.clone(),
            values.iter().map(|a| a.ty.clone()).collect(),
            "",
        );
        self.func.call(bb, &format!("@{symbol}"), values, ret)
    }

    pub(super) fn checked_arithmetic(
        &mut self,
        bb: usize,
        name: &str,
        signed: bool,
        values: &[LlvmVal],
    ) -> (LlvmVal, LlvmVal) {
        let name = format!("{}{name}.with.overflow", if signed { "s" } else { "u" });
        let ty = values[0].ty.clone();
        let flag_ty = match &ty {
            LlvmType::Vector(n, _) => LlvmType::Vector(*n, Box::new(LlvmType::I1)),
            _ => LlvmType::I1,
        };
        let pair = self.intrinsic(
            bb,
            &name,
            values,
            LlvmType::Struct(vec![ty.clone(), flag_ty.clone()]),
        );
        let value = self.func.extractvalue(bb, &pair, 0, ty);
        let overflow = self.func.extractvalue(bb, &pair, 1, flag_ty);
        let overflow = if matches!(overflow.ty, LlvmType::Vector(..)) {
            self.intrinsic(bb, "vector.reduce.or", &[overflow], LlvmType::I1)
        } else {
            overflow
        };
        let valid = self.func.binop(bb, "xor", &overflow, &LlvmVal::bool(true));
        (value, valid)
    }

    pub(super) fn checked_result(
        &mut self,
        bb: usize,
        ret: &Type,
        valid: &LlvmVal,
        value: LlvmVal,
    ) -> LlvmVal {
        let Type::Result { err, .. } = ret else {
            unreachable!()
        };
        let yes = self.emit_sum(bb, ret, VariantId::Ok, &[value]);
        let error = self.emit_sum(bb, err, VariantId::None, &[]);
        let no = self.emit_sum(bb, ret, VariantId::Err, &[error]);
        self.func.select(bb, valid, &yes, &no)
    }

    pub(super) fn numeric(
        &mut self,
        cur: &mut usize,
        op: &BuiltinOp,
        args: &[crate::mir::CallArg],
        ret: &Type,
        span: Span,
    ) -> LlvmVal {
        let values = self.operands(*cur, args);
        let ty = self
            .argument_ty(args.iter().min_by_key(|a| a.parameter).unwrap().value)
            .clone();
        if let Type::Mask(n) = &ty {
            let mut bits = LlvmVal::int(64, 0);
            for i in 0..n.array_length() as usize {
                let bit = self.func.extractvalue(*cur, &values[0], i, LlvmType::I1);
                let bit = self.func.cast(*cur, "zext", &bit, LlvmType::I64);
                let bit = self
                    .func
                    .binop(*cur, "shl", &bit, &LlvmVal::int(64, i as i128));
                bits = self.func.binop(*cur, "or", &bits, &bit);
            }
            return bits;
        }
        if let Type::Simd(elem, n) = &ty {
            let Type::Simd(out, ..) = ret else {
                unreachable!()
            };
            let packed = match op {
                BuiltinOp::Integer(IntegerOp::WrappingAdd) => Some(("add", false)),
                BuiltinOp::Integer(IntegerOp::WrappingSub) => Some(("sub", false)),
                BuiltinOp::Integer(IntegerOp::WrappingMul) => Some(("mul", false)),
                BuiltinOp::Integer(IntegerOp::CountOnes) => Some(("ctpop", true)),
                BuiltinOp::Math(MathOp::Floor) => Some(("floor", true)),
                BuiltinOp::Math(MathOp::Ceil) => Some(("ceil", true)),
                BuiltinOp::Math(MathOp::Trunc) => Some(("trunc", true)),
                BuiltinOp::Math(MathOp::Round) => Some(("roundeven", true)),
                BuiltinOp::MulAdd => Some(("fma", true)),
                _ => None,
            };
            if let Some((name, intrinsic)) = packed {
                let operands = values
                    .iter()
                    .map(|v| self.pack_vector(*cur, v))
                    .collect::<Vec<_>>();
                let value = if intrinsic {
                    self.intrinsic(*cur, name, &operands, operands[0].ty.clone())
                } else {
                    self.func.binop(*cur, name, &operands[0], &operands[1])
                };
                return self.unpack(*cur, &value);
            }
            let mut result = LlvmVal::zero(layout_of(self.module.program, ret).ty);
            for i in 0..n.array_length() as usize {
                let lanes = values
                    .iter()
                    .map(|v| self.lane(*cur, v, i))
                    .collect::<Vec<_>>();
                let v = self.scalar_numeric(cur, op, &lanes, elem, out, span);
                result = self.func.insertvalue(*cur, &result, &v, i);
            }
            return result;
        }
        self.scalar_numeric(cur, op, &values, &ty, ret, span)
    }

    fn scalar_numeric(
        &mut self,
        cur: &mut usize,
        op: &BuiltinOp,
        values: &[LlvmVal],
        ty: &Type,
        ret: &Type,
        span: Span,
    ) -> LlvmVal {
        let a = &values[0];
        let out = layout_of(self.module.program, ret).ty;
        match op {
            BuiltinOp::IndexWiden => a.clone(),
            BuiltinOp::IndexNew => {
                let index = if let Type::Result { ok, .. } = ret {
                    ok.as_ref()
                } else {
                    ret
                };
                let Type::Index(n) = index else {
                    unreachable!()
                };
                let valid = self.func.icmp(
                    *cur,
                    "ult",
                    a,
                    &LlvmVal::int(64, n.as_const_integer().unwrap().max(0)),
                );
                if matches!(ret, Type::Result { .. }) {
                    self.checked_result(*cur, ret, &valid, a.clone())
                } else {
                    self.emit_require(cur, &valid, span, "Index out of bounds");
                    a.clone()
                }
            }
            BuiltinOp::IntegerBytes { width, little } => {
                let mut bytes = LlvmVal::zero(out);
                for i in 0..*width {
                    let byte = if *width == 1 {
                        a.clone()
                    } else {
                        let shifted = self.func.binop(
                            *cur,
                            "lshr",
                            a,
                            &LlvmVal::int(u32::from(*width) * 8, i128::from(i) * 8),
                        );
                        self.func.cast(*cur, "trunc", &shifted, LlvmType::I8)
                    };
                    bytes = self.func.insertvalue(
                        *cur,
                        &bytes,
                        &byte,
                        usize::from(if *little { i } else { width - 1 - i }),
                    );
                }
                bytes
            }
            BuiltinOp::Min | BuiltinOp::Max => {
                let cmp = if *op == BuiltinOp::Min {
                    BinaryOp::Lt
                } else {
                    BinaryOp::Gt
                };
                let first = self.emit_binary(cur, cmp, ty, a, &values[1], span);
                self.func.select(*cur, &first, a, &values[1])
            }
            BuiltinOp::ToBits | BuiltinOp::FromBits => self.func.cast(
                *cur,
                if *ty == Type::Bool { "zext" } else { "bitcast" },
                a,
                out,
            ),
            BuiltinOp::MulAdd => self.intrinsic(*cur, "fma", values, out),
            BuiltinOp::Math(op) => self.math(cur, *op, ty, values, span),
            BuiltinOp::Integer(op) => {
                use IntegerOp::*;
                let (signed, _) = ty.integer_layout().unwrap();
                let LlvmType::Int(width) = a.ty else {
                    unreachable!()
                };
                let name = match op {
                    CountOnes => return self.intrinsic(*cur, "ctpop", values, out),
                    WrappingShl | WrappingShr => {
                        let count = self.func.binop(
                            *cur,
                            "and",
                            &values[1],
                            &LlvmVal::int(width, i128::from(width - 1)),
                        );
                        let name = if *op == WrappingShl {
                            "shl"
                        } else if signed {
                            "ashr"
                        } else {
                            "lshr"
                        };
                        return self.func.binop(*cur, name, a, &count);
                    }
                    WrappingAdd => "add",
                    WrappingSub => "sub",
                    WrappingMul => "mul",
                };
                if matches!(ret, Type::Result { .. }) {
                    let (value, valid) = self.checked_arithmetic(*cur, name, signed, values);
                    self.checked_result(*cur, ret, &valid, value)
                } else {
                    self.func.binop(*cur, name, a, &values[1])
                }
            }
            _ => unreachable!(),
        }
    }

    pub(super) fn exact_lane(
        &mut self,
        bb: usize,
        x: &LlvmVal,
        src: &Type,
        dst: &Type,
    ) -> (LlvmVal, LlvmVal) {
        let to = layout_of(self.module.program, dst).ty;
        let wide = LlvmType::Int(128);
        let signed = src.integer_layout().is_some_and(|s| s.0);
        let f = &mut self.func;
        match (
            matches!(src, Type::F32 | Type::F64),
            matches!(dst, Type::F32 | Type::F64),
        ) {
            (false, false) => {
                let v = f.cast(bb, if signed { "sext" } else { "zext" }, x, wide);
                let (min, max) = dst.integer_bounds().unwrap();
                let lo = f.icmp(bb, "sge", &v, &LlvmVal::int(128, min));
                let hi = f.icmp(bb, "sle", &v, &LlvmVal::int(128, max));
                (f.binop(bb, "and", &lo, &hi), f.cast(bb, "trunc", &v, to))
            }
            (false, true) => {
                let y = f.cast(bb, if signed { "sitofp" } else { "uitofp" }, x, to);
                let back = f.cast(
                    bb,
                    if signed { "fptosi" } else { "fptoui" },
                    &y,
                    wide.clone(),
                );
                let v = f.cast(bb, if signed { "sext" } else { "zext" }, x, wide);
                (f.icmp(bb, "eq", &back, &v), y)
            }
            (true, true) => {
                let finite = self.fpclass(bb, x, MathOp::IsFinite);
                if src == dst {
                    return (finite, x.clone());
                }
                let (a, b) = if *src == Type::F32 {
                    ("fpext", "fptrunc")
                } else {
                    ("fptrunc", "fpext")
                };
                let f = &mut self.func;
                let y = f.cast(bb, a, x, to);
                let back = f.cast(bb, b, &y, x.ty.clone());
                let equal = f.fcmp(bb, "oeq", &back, x);
                (f.binop(bb, "and", &finite, &equal), y)
            }
            (true, false) => {
                let literal = |n: i128| {
                    if *src == Type::F32 {
                        LlvmVal::float_f32(n as f32)
                    } else {
                        LlvmVal::float_f64(n as f64)
                    }
                };
                let (min, max) = dst.integer_bounds().unwrap();
                let lo = f.fcmp(bb, "oge", x, &literal(min));
                let hi = f.fcmp(bb, "olt", x, &literal(max + 1));
                let range = f.binop(bb, "and", &lo, &hi);
                let trunc = self.intrinsic(bb, "trunc", std::slice::from_ref(x), x.ty.clone());
                let integral = self.func.fcmp(bb, "oeq", x, &trunc);
                let valid = self.func.binop(bb, "and", &range, &integral);
                // Reject out-of-range lanes before conversion; invalid inputs must never produce poison.
                let safe = self.func.select(bb, &valid, x, &literal(0));
                let cast = if dst.integer_layout().unwrap().0 {
                    "fptosi"
                } else {
                    "fptoui"
                };
                (valid, self.func.cast(bb, cast, &safe, to))
            }
        }
    }

    fn fpclass(&mut self, bb: usize, x: &LlvmVal, op: MathOp) -> LlvmVal {
        let mask = match op {
            MathOp::IsNan => 0x003,
            MathOp::IsInfinite => 0x204,
            MathOp::IsFinite => 0x1f8,
            _ => unreachable!(),
        };
        self.intrinsic(
            bb,
            "is.fpclass",
            &[x.clone(), LlvmVal::int(32, mask)],
            LlvmType::I1,
        )
    }

    fn math(
        &mut self,
        cur: &mut usize,
        op: MathOp,
        ty: &Type,
        values: &[LlvmVal],
        span: Span,
    ) -> LlvmVal {
        use MathOp::*;
        let a = &values[0];
        let name = match op {
            Clamp => {
                let (lo, hi) = (&values[1], &values[2]);
                let valid = self.emit_binary(cur, BinaryOp::Le, ty, lo, hi, span);
                self.emit_require(cur, &valid, span, "invalid clamp bounds");
                let below = self.emit_binary(cur, BinaryOp::Lt, ty, a, lo, span);
                let above = self.emit_binary(cur, BinaryOp::Gt, ty, a, hi, span);
                let upper = self.func.select(*cur, &above, hi, a);
                return self.func.select(*cur, &below, lo, &upper);
            }
            Abs if ty.integer_layout().is_some() => {
                if !ty.integer_layout().unwrap().0 {
                    return a.clone();
                }
                let zero = LlvmVal::zero(a.ty.clone());
                let neg = self.emit_binary(cur, BinaryOp::Sub, ty, &zero, a, span);
                let negative = self.func.icmp(*cur, "slt", a, &zero);
                return self.func.select(*cur, &negative, &neg, a);
            }
            IsNan | IsInfinite | IsFinite => return self.fpclass(*cur, a, op),
            Abs => "fabs",
            Sqrt => "sqrt",
            Floor => "floor",
            Ceil => "ceil",
            Trunc => "trunc",
            Round => "roundeven",
            Min => "minimum",
            Max => "maximum",
            Sin => "sin",
            Cos => "cos",
            Tan => "tan",
            Atan2 => "atan2",
            Exp => "exp",
            Ln => "log",
            Log2 => "log2",
            Log10 => "log10",
            Pow => "pow",
        };
        self.intrinsic(*cur, name, values, a.ty.clone())
    }
}
