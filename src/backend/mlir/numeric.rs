use super::{BinaryOp, Function, Span, Type, UnaryOp, Value, layout};
use crate::checked::AsciiOp;

pub(super) fn signed(ty: &Type) -> bool {
    matches!(ty, Type::Int | Type::I8 | Type::I16 | Type::I32 | Type::I64)
}

fn comparison(op: BinaryOp) -> Option<&'static str> {
    Some(match op {
        BinaryOp::Eq => "eq",
        BinaryOp::Ne => "ne",
        BinaryOp::Lt => "lt",
        BinaryOp::Le => "le",
        BinaryOp::Gt => "gt",
        BinaryOp::Ge => "ge",
        _ => return None,
    })
}

impl Function<'_, '_> {
    pub(super) fn ascii(&mut self, op: AsciiOp, byte: &Value) -> Value {
        use AsciiOp::*;
        let in_range = |this: &mut Self, low, high| {
            let low = this.int("i8", low);
            let high = this.int("i8", high);
            let above = this.icmp("uge", byte, &low);
            let below = this.icmp("ule", byte, &high);
            this.op("and", &above, &below)
        };
        match op {
            Digit => in_range(self, b'0', b'9'),
            Whitespace => {
                let low = in_range(self, b'\t', b'\n');
                let high = in_range(self, b'\x0c', b'\r');
                let controls = self.op("or", &low, &high);
                let space = self.int("i8", b' ');
                let space = self.icmp("eq", byte, &space);
                self.op("or", &space, &controls)
            }
            Alphabetic | Alphanumeric => {
                let upper = in_range(self, b'A', b'Z');
                let lower = in_range(self, b'a', b'z');
                let letter = self.op("or", &upper, &lower);
                if matches!(op, Alphanumeric) {
                    let digit = in_range(self, b'0', b'9');
                    self.op("or", &letter, &digit)
                } else {
                    letter
                }
            }
            Lowercase | Uppercase => {
                let change = if matches!(op, Lowercase) {
                    in_range(self, b'A', b'Z')
                } else {
                    in_range(self, b'a', b'z')
                };
                let case = self.int("i8", 0x20);
                let flipped = self.op("xor", byte, &case);
                self.select(&change, &flipped, byte)
            }
        }
    }

    pub(super) fn cast(&mut self, op: &str, value: &Value, ir: &str) -> Value {
        self.value(
            ir,
            format_args!("llvm.{op} {} : {} to {ir}", value.name, value.ir),
        )
    }

    pub(super) fn extend(&mut self, value: &Value, ir: &str, signed: bool) -> Value {
        if value.ir == ir {
            value.clone()
        } else {
            self.cast(if signed { "sext" } else { "zext" }, value, ir)
        }
    }

    pub(super) fn fcmp(&mut self, predicate: &str, a: &Value, b: &Value) -> Value {
        self.value(
            "i1",
            format_args!(
                "llvm.fcmp \"{predicate}\" {}, {} : {}",
                a.name, b.name, a.ir
            ),
        )
    }

    /// A float constant of the requested IR width, materialized from bits so
    /// the exact value (including subnormals and signed zero) survives.
    pub(super) fn float_const(&mut self, ir: &str, value: f64) -> Value {
        if ir == "f32" {
            let bits = self.int("i32", (value as f32).to_bits());
            self.cast("bitcast", &bits, ir)
        } else {
            let bits = self.int("i64", value.to_bits());
            self.cast("bitcast", &bits, ir)
        }
    }

    pub(super) fn icmp(&mut self, predicate: &str, a: &Value, b: &Value) -> Value {
        self.value(
            "i1",
            format_args!(
                "llvm.icmp \"{predicate}\" {}, {} : {}",
                a.name, b.name, a.ir
            ),
        )
    }

    pub(super) fn op(&mut self, op: &str, a: &Value, b: &Value) -> Value {
        self.value(
            &a.ir,
            format_args!("llvm.{op} {}, {} : {}", a.name, b.name, a.ir),
        )
    }

    pub(super) fn invert(&mut self, value: &Value) -> Value {
        let mask = self.int(&value.ir, -1);
        self.op("xor", value, &mask)
    }

    pub(super) fn select(&mut self, condition: &Value, yes: &Value, no: &Value) -> Value {
        self.value(
            &yes.ir,
            format_args!(
                "llvm.select {}, {}, {} : i1, {}",
                condition.name, yes.name, no.name, yes.ir,
            ),
        )
    }

    pub(super) fn unary(&mut self, op: UnaryOp, ty: &Type, value: &Value, span: Span) -> Value {
        if matches!(ty, Type::Mask(_)) {
            return self.vector_bit_not(ty, value);
        }
        if let Type::Simd(elem, n) = ty {
            let ir = self.ty(elem);
            if matches!(op, UnaryOp::BitNot) {
                return self.vector_bit_not(ty, value);
            }
            if matches!(op, UnaryOp::Negate) && matches!(elem.as_ref(), Type::F32 | Type::F64) {
                return self.vector_unary("fneg", ty, value);
            }
            return self.simd_map(&value.ir, n.array_length(), |this, i| {
                let lane = this.extract(value, i, &ir);
                this.unary(op, elem, &lane, span)
            });
        }
        match op {
            UnaryOp::BitNot | UnaryOp::Not => self.invert(value),
            UnaryOp::Negate if matches!(ty, Type::F32 | Type::F64) => self.value(
                &value.ir,
                format_args!("llvm.fneg {} : {}", value.name, value.ir),
            ),
            UnaryOp::Negate => {
                let zero = self.int(&value.ir, 0);
                self.binary(BinaryOp::Sub, ty, &zero, value, span)
            }
        }
    }

    pub(super) fn integer_with_overflow(
        &mut self,
        op: BinaryOp,
        ty: &Type,
        a: &Value,
        b: &Value,
    ) -> (Value, Value) {
        let sign = if signed(ty) { "s" } else { "u" };
        let name = match op {
            BinaryOp::Add => "add",
            BinaryOp::Sub => "sub",
            BinaryOp::Mul => "mul",
            _ => unreachable!(),
        };
        let ir = layout::aggregate([a.ir.clone(), "i1".into()]);
        let pair = self.value(
            &ir,
            format_args!(
                "\"llvm.intr.{sign}{name}.with.overflow\"({}, {}) : ({}, {}) -> {ir}",
                a.name, b.name, a.ir, a.ir,
            ),
        );
        (self.extract(&pair, 0, &a.ir), self.extract(&pair, 1, "i1"))
    }

    pub(super) fn binary(
        &mut self,
        op: BinaryOp,
        ty: &Type,
        a: &Value,
        b: &Value,
        span: Span,
    ) -> Value {
        use BinaryOp::*;
        if matches!(ty, Type::Simd(..) | Type::Mask(_)) {
            let (elem, n) = super::simd::shape(ty);
            let ir = self.ty(elem);
            let instruction = match op {
                BitAnd => Some("and"),
                BitOr => Some("or"),
                BitXor => Some("xor"),
                Add if matches!(elem, Type::F32 | Type::F64) => Some("fadd"),
                Sub if matches!(elem, Type::F32 | Type::F64) => Some("fsub"),
                Mul if matches!(elem, Type::F32 | Type::F64) => Some("fmul"),
                Div if matches!(elem, Type::F32 | Type::F64) => Some("fdiv"),
                Shl => return self.vector_shift(true, ty, a, b, span),
                Shr => return self.vector_shift(false, ty, a, b, span),
                _ => None,
            };
            if let Some(instruction) = instruction {
                return self.vector_binary(instruction, ty, a, b);
            }
            return self.simd_map(&a.ir, n, |this, i| {
                let left = this.extract(a, i, &ir);
                let right = this.extract(b, i, &ir);
                this.binary(op, elem, &left, &right, span)
            });
        }
        if matches!(ty, Type::F32 | Type::F64) {
            if let Some(predicate) = comparison(op) {
                let order = if op == Ne { "u" } else { "o" };
                return self.value(
                    "i1",
                    format_args!(
                        "llvm.fcmp \"{order}{predicate}\" {}, {} : {}",
                        a.name, b.name, a.ir
                    ),
                );
            }
            let instruction = match op {
                Add => "fadd",
                Sub => "fsub",
                Mul => "fmul",
                Div => "fdiv",
                _ => unreachable!("checked float operator"),
            };
            return self.op(instruction, a, b);
        }
        let is_signed = signed(ty);
        if let Some(predicate) = comparison(op) {
            let (a, b, is_signed) = if *ty == Type::Text {
                let a = self.text_view(a);
                let b = self.text_view(b);
                return self.binary(op, &Type::Str, &a, &b, span);
            } else if *ty == Type::Str
                || matches!(ty, Type::Span(elem) | Type::MutSpan(elem) if **elem == Type::U8)
            {
                let (a_ptr, a_len) = self.view_parts(a);
                let (b_ptr, b_len) = self.view_parts(b);
                (
                    self.call("__vero_compare_bytes", &[a_ptr, a_len, b_ptr, b_len], "i32"),
                    self.int("i32", 0),
                    true,
                )
            } else {
                (a.clone(), b.clone(), is_signed)
            };
            let prefix = match op {
                Eq | Ne => "",
                _ if is_signed => "s",
                _ => "u",
            };
            return self.icmp(&format!("{prefix}{predicate}"), &a, &b);
        }
        match op {
            Add | Sub | Mul => {
                let (value, overflow) = self.integer_with_overflow(op, ty, a, b);
                let valid = self.invert(&overflow);
                self.require(&valid, span, "integer overflow");
                value
            }
            Div | Rem => {
                let zero = self.int(&a.ir, 0);
                let nonzero = self.icmp("ne", b, &zero);
                self.require(&nonzero, span, "division by zero");
                let mut divisor = b.clone();
                if is_signed {
                    let (minimum, _) = ty.integer_bounds().unwrap();
                    let min = self.int(&a.ir, minimum);
                    let neg_one = self.int(&a.ir, -1);
                    let is_min = self.icmp("eq", a, &min);
                    let is_neg_one = self.icmp("eq", b, &neg_one);
                    let exceptional = self.op("and", &is_min, &is_neg_one);
                    if op == Div {
                        let valid = self.invert(&exceptional);
                        self.require(&valid, span, "integer division overflow");
                    } else {
                        // MIN % -1 is zero in Vero. LLVM srem would be poison.
                        let one = self.int(&a.ir, 1);
                        divisor = self.select(&exceptional, &one, b);
                    }
                }
                let instruction = match (op, is_signed) {
                    (Div, true) => "sdiv",
                    (Div, false) => "udiv",
                    (Rem, true) => "srem",
                    (Rem, false) => "urem",
                    _ => unreachable!(),
                };
                self.op(instruction, a, &divisor)
            }
            Shl | Shr => {
                let width = self.int(&a.ir, &a.ir[1..]);
                let in_range = self.icmp("ult", b, &width);
                self.require(&in_range, span, "shift count out of bounds");
                let right = if is_signed { "ashr" } else { "lshr" };
                if op == Shr {
                    return self.op(right, a, b);
                }
                let shifted = self.op("shl", a, b);
                let restored = self.op(right, &shifted, b);
                let valid = self.icmp("eq", a, &restored);
                self.require(&valid, span, "left shift overflow");
                shifted
            }
            BitAnd => self.op("and", a, b),
            BitOr => self.op("or", a, b),
            BitXor => self.op("xor", a, b),
            _ => unreachable!("checked scalar operator"),
        }
    }
}
