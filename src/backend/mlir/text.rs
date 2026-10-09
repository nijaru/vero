use super::{Emitter, PTR, Value};
use crate::ir::{BuiltinVariant, Tag, Ty};

impl Emitter<'_, '_> {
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
        let offset = self.materialize(&Ty::Integer(crate::ir::IntegerType::U64), &offset);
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
}
