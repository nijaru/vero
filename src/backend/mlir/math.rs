//! Native scalar math over checked operands; no fast-math flags.

use super::{BinaryOp, Function, Span, Type, UnaryOp, Value, numeric};
use crate::checked::{CheckedArgument, MathOp};

impl<'p> Function<'_, 'p> {
    pub(super) fn math_operation(
        &mut self,
        op: MathOp,
        args: &'p [CheckedArgument],
        span: Span,
    ) -> Option<Value> {
        use MathOp::*;
        let ty = &args[0].value.ty;
        let operands = self.intrinsic_operands(args)?;
        let a = &operands[0];
        if let Type::Simd(elem, n) = ty {
            let lanes = n.array_length();
            let lane_ir = self.ty(elem);
            if matches!(op, Round) {
                return Some(self.simd_map(&a.ir, lanes, |this, i| {
                    let lane = this.extract(a, i, &lane_ir);
                    this.round_ties_even(&lane, elem)
                }));
            }
            let intrinsic = match op {
                Floor => "floor",
                Ceil => "ceil",
                Trunc => "trunc",
                _ => unreachable!("checked SIMD math op"),
            };
            let packed = self.pack_vector(a, &lane_ir, lanes);
            let vec_ir = format!("vector<{lanes}x{lane_ir}>");
            let rounded = self.value(
                &vec_ir,
                format_args!(
                    "\"llvm.intr.{intrinsic}\"({}) : ({vec_ir}) -> {vec_ir}",
                    packed.name
                ),
            );
            return Some(self.unpack_vector(&rounded, &a.ir, &lane_ir, lanes));
        }
        if matches!(op, Clamp) {
            let lo = &operands[1];
            let hi = &operands[2];
            // The ordered float comparison also rejects either NaN bound.
            let valid = self.binary(BinaryOp::Le, ty, lo, hi, span);
            self.require(&valid, span, "invalid clamp bounds");
            let below = self.binary(BinaryOp::Lt, ty, a, lo, span);
            let above = self.binary(BinaryOp::Gt, ty, a, hi, span);
            let upper = self.select(&above, hi, a);
            return Some(self.select(&below, lo, &upper));
        }
        if ty.integer_bounds().is_some() {
            debug_assert!(matches!(op, Abs));
            if !numeric::signed(ty) {
                return Some(a.clone());
            }
            let zero = self.int(&a.ir, 0);
            let negative = self.icmp("slt", a, &zero);
            // Negate only a negative operand; the checked path traps at MIN.
            return self.choose(
                &negative,
                &a.ir,
                |this| Some(this.unary(UnaryOp::Negate, ty, a, span)),
                |_| Some(a.clone()),
            );
        }
        if op.is_predicate() {
            // llvm.is.fpclass masks (include both signs and both NaN classes).
            let mask = match op {
                IsNan => 0x003,
                IsInfinite => 0x204,
                IsFinite => 0x1f8,
                _ => unreachable!(),
            };
            return Some(self.value(
                "i1",
                format_args!(
                    "\"llvm.intr.is.fpclass\"({}) <{{bit = {mask} : i32}}> : ({}) -> i1",
                    a.name, a.ir
                ),
            ));
        }
        if matches!(op, Round) {
            return Some(self.round_ties_even(a, ty));
        }
        let intrinsic = match op {
            Abs => "fabs",
            Sqrt => "sqrt",
            Floor => "floor",
            Ceil => "ceil",
            Trunc => "trunc",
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
            Clamp | Round | IsNan | IsInfinite | IsFinite => unreachable!("handled above"),
        };
        Some(match operands.as_slice() {
            [a] => self.math_unary(intrinsic, a),
            [a, b] => self.math_binary(intrinsic, a, b),
            _ => unreachable!("checked math arity"),
        })
    }

    fn math_unary(&mut self, name: &str, a: &Value) -> Value {
        self.value(
            &a.ir,
            format_args!("\"llvm.intr.{name}\"({}) : ({}) -> {}", a.name, a.ir, a.ir),
        )
    }

    fn math_binary(&mut self, name: &str, a: &Value, b: &Value) -> Value {
        self.value(
            &a.ir,
            format_args!(
                "\"llvm.intr.{name}\"({}, {}) : ({}, {}) -> {}",
                a.name, b.name, a.ir, b.ir, a.ir
            ),
        )
    }

    fn round_ties_even(&mut self, a: &Value, ty: &Type) -> Value {
        // Avoid LLVM's roundeven libcall on targets without a native instruction:
        // it is not available in libSystem on x86-64. Adding 2^fraction to a
        // smaller magnitude rounds to integer spacing; subtraction is exact.
        // Larger finite inputs are already integral. Keep their bits, and those
        // of non-finite inputs, and restore the sign of rounded values (incl. 0).
        let limit = match ty {
            Type::F32 => (1u64 << 23) as f64,
            Type::F64 => (1u64 << 52) as f64,
            _ => unreachable!("checked float type"),
        };
        let limit = self.float_const(&a.ir, limit);
        let magnitude = self.math_unary("fabs", a);
        let small = self.fcmp("olt", &magnitude, &limit);
        let biased = self.op("fadd", &magnitude, &limit);
        let integral = self.op("fsub", &biased, &limit);
        let signed = self.math_binary("copysign", &integral, a);
        self.select(&small, &signed, a)
    }
}
