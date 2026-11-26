use super::{Emitter, PTR, Value};
use crate::ir::{BuiltinVariant, Tag, Ty};

impl Emitter<'_, '_> {
    pub(super) fn split_at_mut(&mut self, args: &[Value], ty: &Ty) -> Value {
        let Ty::Slice(item) = &args[0].ty else {
            unreachable!("checked split receiver");
        };
        let Ty::Tuple(children) = ty else {
            unreachable!("checked split result");
        };
        let (data, len) = self.descriptor(&args[0]);
        let mid = self.load(&args[1]);
        // Length is in 0..=int.MAX. Unsigned comparison rejects negative mid
        // too. No child pointer, offset arithmetic or element read precedes it.
        let invalid = self.cmp("ugt", &mid, &len);
        self.trap_if(&invalid, 3);
        let size = self.module.types.entries[self.module.ty(item)].size;
        let size = self.constant(size as i64);
        let offset = self.op(format!("arith.muli {mid}, {size} : i64"));
        // Unflagged GEP admits zero offset on empty aligned sentinels and
        // coincident ZST positions; the checker owns logical separation.
        let tail = self.op(format!(
            "llvm.getelementptr {data}[{offset}] : ({PTR}, i64) -> {PTR}, i8"
        ));
        let rest = self.op(format!("arith.subi {len}, {mid} : i64"));
        let left = self.view(&data, &mid, &children[0]);
        let right = self.view(&tail, &rest, &children[1]);
        let result = self.slot(ty, true);
        let first = self.field(&result, 0);
        let second = self.field(&result, 1);
        self.transfer(&first, &left);
        self.transfer(&second, &right);
        result
    }

    pub(super) fn validate_text(&mut self, input: &Value, ty: &Ty) -> Value {
        let Ty::Result(text_ty, error_ty) = ty else {
            unreachable!("checked validation result")
        };
        let (data, len) = self.descriptor(input);
        // The scalar ABI returns len for valid input; every invalid sequence
        // starts strictly before len, including a truncated final sequence.
        let offset = self
            .rt(
                "k_rt_text_validate",
                &[(&data, PTR), (&len, "i64")],
                Some("i64"),
            )
            .unwrap();
        let valid = self.cmp("eq", &offset, &len);
        let success = self.label();
        let failure = self.label();
        let join = self.label();
        let result = self.slot(ty, true);
        self.cond(&valid, &success, &failure);
        self.mark(&success);
        let text = self.view(&data, &len, text_ty);
        let ok = self.construct(ty, Tag::Ok, Some(&text));
        self.transfer(&result, &ok);
        self.br(&join);
        self.mark(&failure);
        let offset = self.materialize(&BuiltinVariant::InvalidSequence.payload().unwrap(), &offset);
        let error = self.construct(
            error_ty,
            Tag::Builtin(BuiltinVariant::InvalidSequence),
            Some(&offset),
        );
        let err = self.construct(ty, Tag::Err, Some(&error));
        self.transfer(&result, &err);
        self.br(&join);
        self.mark(&join);
        result
    }

    pub(super) fn slice_view(&mut self, args: &[Value], ty: &Ty, fallible: bool) -> Value {
        let (data, len) = self.descriptor(&args[0]);
        let start = self.load(&args[1]);
        let end = self.load(&args[2]);
        let status = if matches!(args[0].ty, Ty::TextView(_)) {
            self.rt(
                "k_rt_text_slice_status",
                &[(&data, PTR), (&len, "i64"), (&start, "i64"), (&end, "i64")],
                Some("i64"),
            )
        } else {
            self.rt(
                "k_rt_slice_status",
                &[(&len, "i64"), (&start, "i64"), (&end, "i64")],
                Some("i64"),
            )
        }
        .unwrap();
        let zero = self.constant(0);
        let one = self.constant(1);
        if !fallible {
            let bounds = self.cmp("eq", &status, &one);
            self.trap_if(&bounds, 3);
            let boundary = self.cmp("ne", &status, &zero);
            self.trap_if(&boundary, 10);
            return self.sliced_descriptor(&data, &start, &end, ty);
        }
        let Ty::Result(view_ty, error_ty) = ty else {
            unreachable!("checked fallible slicing result")
        };
        let valid = self.cmp("eq", &status, &zero);
        let success = self.label();
        let failure = self.label();
        let bounds = self.label();
        let boundary = self.label();
        let join = self.label();
        let result = self.slot(ty, true);
        self.cond(&valid, &success, &failure);
        self.mark(&success);
        let view = self.sliced_descriptor(&data, &start, &end, view_ty);
        let ok = self.construct(ty, Tag::Ok, Some(&view));
        self.transfer(&result, &ok);
        self.br(&join);
        self.mark(&failure);
        let invalid_bounds = self.cmp("eq", &status, &one);
        self.cond(&invalid_bounds, &bounds, &boundary);
        self.mark(&bounds);
        let error = self.construct(error_ty, Tag::Builtin(BuiltinVariant::Bounds), None);
        let err = self.construct(ty, Tag::Err, Some(&error));
        self.transfer(&result, &err);
        self.br(&join);
        self.mark(&boundary);
        let two = self.constant(2);
        let invalid_start = self.cmp("eq", &status, &two);
        let offset = self.op(format!(
            "arith.select {invalid_start}, {start}, {end} : i64"
        ));
        let offset = self.materialize(&BuiltinVariant::Boundary.payload().unwrap(), &offset);
        let error = self.construct(
            error_ty,
            Tag::Builtin(BuiltinVariant::Boundary),
            Some(&offset),
        );
        let err = self.construct(ty, Tag::Err, Some(&error));
        self.transfer(&result, &err);
        self.br(&join);
        self.mark(&join);
        result
    }

    fn sliced_descriptor(&mut self, data: &str, start: &str, end: &str, ty: &Ty) -> Value {
        // Construct pointers only on the checked success edge. Neither bounds
        // failure nor a non-boundary endpoint can produce a TextView.
        let offset = if let Ty::Reference { referent, .. } = ty {
            let Ty::Slice(item) = referent.as_ref() else {
                unreachable!("checked slice descriptor")
            };
            let size = self.module.types.entries[self.module.ty(item)].size;
            let size = self.constant(size as i64);
            self.op(format!("arith.muli {start}, {size} : i64"))
        } else {
            start.to_owned()
        };
        let data = self.op(format!(
            "llvm.getelementptr {data}[{offset}] : ({PTR}, i64) -> {PTR}, i8"
        ));
        let len = self.op(format!("arith.subi {end}, {start} : i64"));
        self.view(&data, &len, ty)
    }
}
