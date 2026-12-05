use super::{BinaryOp, Function, Span, Type, Value, VariantId, numeric};
use crate::checked::{BuiltinOp, CheckedArgument, CheckedExpr};

impl<'p> Function<'_, 'p> {
    fn sequence(&mut self, expr: &'p CheckedExpr) -> Option<Value> {
        match expr.ty {
            Type::Array { len, .. } => self.array_view(expr, len),
            _ => self.expr(expr),
        }
    }

    pub(super) fn builtin(
        &mut self,
        operation: &BuiltinOp,
        args: &'p [CheckedArgument],
        ty: &Type,
        span: Span,
    ) -> Option<Value> {
        use BuiltinOp::*;
        let receiver = &args[0].value;
        let argument = || &args[1].value;
        let value = match operation {
            Assert => {
                let valid = self.expr(receiver)?;
                self.require(&valid, span, "assertion failed");
                self.unit()
            }
            Drop => {
                let owner = self.expr(receiver)?;
                self.drop_value(&owner, &receiver.ty);
                self.unit()
            }
            Min | Max => {
                let a = self.expr(receiver)?;
                let b = self.expr(argument())?;
                let op = if matches!(operation, Min) {
                    BinaryOp::Lt
                } else {
                    BinaryOp::Gt
                };
                let first = self.binary(op, &receiver.ty, &a, &b, span);
                self.select(&first, &a, &b)
            }
            Len | IsEmpty => {
                let len = if let Type::Array { len, .. } = receiver.ty {
                    self.address(receiver)?;
                    self.int("i64", len)
                } else {
                    let view = self.expr(receiver)?;
                    self.extract(&view, 1, "i64")
                };
                if matches!(operation, IsEmpty) {
                    let zero = self.int("i64", 0);
                    self.icmp("eq", &len, &zero)
                } else {
                    len
                }
            }
            Span | SpanMut | AsBytes => self.sequence(receiver)?,
            Convert { target, fallible } => {
                let value = self.expr(receiver)?;
                let wide = self.extend(&value, "i128", numeric::signed(&receiver.ty));
                let (min, max) = target.integer_bounds().unwrap();
                let min = self.int("i128", min);
                let max = self.int("i128", max);
                let above = self.icmp("sge", &wide, &min);
                let below = self.icmp("sle", &wide, &max);
                let valid = self.op("and", &above, &below);
                let converted = self.cast("trunc", &wide, &self.ty(target));
                return self.checked_builtin(
                    &valid,
                    *fallible,
                    ty,
                    span,
                    "integer conversion out of range",
                    |_, _| converted,
                );
            }
            Get => {
                let view = self.sequence(receiver)?;
                let index = self.expr(argument())?;
                let (ptr, len) = self.view_parts(&view);
                let valid = self.icmp("ult", &index, &len);
                let elem = receiver.ty.element().unwrap_or(&Type::U8);
                return self.choose(
                    &valid,
                    &self.ty(ty),
                    |this| {
                        let address = this.element_ptr(&ptr, &this.ty(elem), &index);
                        let value = this.load(&address, &this.ty(elem));
                        Some(this.sum(ty, VariantId::Some, &[(0, value)]))
                    },
                    |this| Some(this.sum(ty, VariantId::None, &[])),
                );
            }
            Slice { fallible } => {
                let view = self.sequence(receiver)?;
                let range = self.expr(argument())?;
                return self.slice(&view, &range, &receiver.ty, ty, span, *fallible);
            }
            SplitAt => {
                let view = self.sequence(receiver)?;
                let index = self.expr(argument())?;
                let (ptr, len) = self.view_parts(&view);
                let valid = self.icmp("ule", &index, &len);
                self.require(&valid, span, "split index out of bounds");
                let left = self.view(&ptr, &index);
                let right_ptr =
                    self.element_ptr(&ptr, &self.ty(receiver.ty.element().unwrap()), &index);
                let right_len = self.op("sub", &len, &index);
                let right = self.view(&right_ptr, &right_len);
                let tuple = self.zero(&self.ty(ty));
                let tuple = self.insert(&tuple, 0, &left);
                self.insert(&tuple, 1, &right)
            }
            ReadEndian {
                width,
                little,
                fallible,
            } => {
                let view = self.sequence(receiver)?;
                let offset = self.expr(argument())?;
                let (ptr, len) = self.view_parts(&view);
                let count = self.int("i64", width);
                let last = self.op("sub", &len, &count);
                let enough = self.icmp("uge", &len, &count);
                let within = self.icmp("ule", &offset, &last);
                let valid = self.op("and", &enough, &within);
                return self.checked_builtin(
                    &valid,
                    *fallible,
                    ty,
                    span,
                    "endian read out of bounds",
                    |this, _| this.read_bytes(&ptr, &offset, *width, *little),
                );
            }
        };
        Some(value)
    }

    fn checked_builtin(
        &mut self,
        valid: &Value,
        fallible: bool,
        ty: &Type,
        span: Span,
        message: &str,
        success: impl FnOnce(&mut Self, &Type) -> Value,
    ) -> Option<Value> {
        if !fallible {
            self.require(valid, span, message);
            return Some(success(self, ty));
        }
        let Type::Result { ok, err } = ty else {
            unreachable!("checked fallible builtin")
        };
        self.choose(
            valid,
            &self.ty(ty),
            |this| {
                let value = success(this, ok);
                Some(this.sum(ty, VariantId::Ok, &[(0, value)]))
            },
            |this| {
                let error = this.sum(err, VariantId::None, &[]);
                Some(this.sum(ty, VariantId::Err, &[(0, error)]))
            },
        )
    }

    fn slice(
        &mut self,
        view: &Value,
        range: &Value,
        source: &Type,
        ty: &Type,
        span: Span,
        fallible: bool,
    ) -> Option<Value> {
        let (ptr, len) = self.view_parts(view);
        let start = self.extract(range, 0, "i64");
        let stop = self.extract(range, 1, "i64");
        let inclusive = self.extract(range, 2, "i1");
        let open = self.extract(range, 3, "i1");
        let stop = self.select(&open, &len, &stop);
        let ordered = self.icmp("ule", &start, &stop);
        let half_open_ok = self.icmp("ule", &stop, &len);
        let inclusive_ok = self.icmp("ult", &stop, &len);
        let upper_ok = self.select(&inclusive, &inclusive_ok, &half_open_ok);
        let mut valid = self.op("and", &ordered, &upper_ok);
        let extra = self.extend(&inclusive, "i64", false);
        let end = self.op("add", &stop, &extra);
        if *source == Type::Str {
            // Never inspect a byte until both endpoints have passed the numeric check.
            valid = self.choose(
                &valid,
                "i1",
                |this| {
                    let a = this.call(
                        "__vero_str_boundary",
                        &[ptr.clone(), len.clone(), start.clone()],
                        "i32",
                    );
                    let b = this.call(
                        "__vero_str_boundary",
                        &[ptr.clone(), len.clone(), end.clone()],
                        "i32",
                    );
                    let both = this.op("and", &a, &b);
                    Some(this.cast("trunc", &both, "i1"))
                },
                |this| Some(this.boolean(false)),
            )?;
        }
        let elem = self.ty(source.element().unwrap_or(&Type::U8));
        self.checked_builtin(
            &valid,
            fallible,
            ty,
            span,
            "slice bounds out of range",
            |this, _| {
                let first = this.element_ptr(&ptr, &elem, &start);
                let count = this.op("sub", &end, &start);
                this.view(&first, &count)
            },
        )
    }

    fn read_bytes(&mut self, ptr: &Value, offset: &Value, width: u8, little: bool) -> Value {
        let ir = format!("i{}", width * 8);
        let mut value = self.int(&ir, 0);
        for i in 0..width {
            let delta = self.int("i64", i);
            let index = self.op("add", offset, &delta);
            let address = self.element_ptr(ptr, "i8", &index);
            let byte = self.load(&address, "i8");
            let byte = self.extend(&byte, &ir, false);
            let shift = self.int(&ir, 8 * if little { i } else { width - 1 - i });
            let byte = self.op("shl", &byte, &shift);
            value = self.op("or", &value, &byte);
        }
        value
    }
}
