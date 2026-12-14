use super::*;

impl<'p> Function<'_, 'p> {
    pub(super) fn extract(&mut self, aggregate: &Value, index: usize, ir: &str) -> Value {
        self.value(
            ir,
            format_args!(
                "llvm.extractvalue {}[{index}] : {}",
                aggregate.name, aggregate.ir
            ),
        )
    }

    pub(super) fn insert(&mut self, aggregate: &Value, index: usize, field: &Value) -> Value {
        self.value(
            &aggregate.ir,
            format_args!(
                "llvm.insertvalue {}, {}[{index}] : {}",
                field.name, aggregate.name, aggregate.ir
            ),
        )
    }

    pub(super) fn view(&mut self, ptr: &Value, len: &Value) -> Value {
        let value = self.zero(VIEW);
        let value = self.insert(&value, 0, ptr);
        self.insert(&value, 1, len)
    }

    pub(super) fn view_parts(&mut self, value: &Value) -> (Value, Value) {
        (
            self.extract(value, 0, "!llvm.ptr"),
            self.extract(value, 1, "i64"),
        )
    }

    pub(super) fn tag_is(&mut self, value: &Value, variant: VariantId) -> Value {
        let actual = self.extract(value, 0, "i32");
        let expected = self.int("i32", layout::tag(variant));
        self.icmp("eq", &actual, &expected)
    }

    fn payload_ptr(&mut self, value: &Value, sum_ir: &str) -> Value {
        self.gep(value, sum_ir, "0, 1", "")
    }

    pub(super) fn sum(
        &mut self,
        ty: &Type,
        variant: VariantId,
        values: &[(usize, Value)],
    ) -> Value {
        let ir = self.ty(ty);
        let zero = self.zero(&ir);
        let tag = self.int("i32", layout::tag(variant));
        let tagged = self.insert(&zero, 0, &tag);
        if values.iter().all(|(_, value)| value.ir == UNIT) {
            return tagged;
        }
        let slot = self.spill(&tagged);
        let ptr = self.payload_ptr(&slot, &ir);
        let payload = layout::aggregate(
            layout::fields(self.module.program, ty, variant)
                .iter()
                .map(|ty| self.ty(ty)),
        );
        for (index, value) in values {
            let field = self.gep(&ptr, &payload, &format!("0, {index}"), "");
            self.store(&field, value);
        }
        self.load(&slot, &ir)
    }

    pub(super) fn payload_field(
        &mut self,
        slot: &Value,
        sum_ty: &Type,
        variant: VariantId,
        index: usize,
    ) -> Value {
        let fields = layout::fields(self.module.program, sum_ty, variant);
        let field = self.payload_field_ptr(slot, sum_ty, variant, index);
        self.load(&field, &self.ty(fields[index]))
    }

    pub(super) fn payload_field_ptr(
        &mut self,
        slot: &Value,
        sum_ty: &Type,
        variant: VariantId,
        index: usize,
    ) -> Value {
        let payload = layout::aggregate(
            layout::fields(self.module.program, sum_ty, variant)
                .iter()
                .map(|ty| self.ty(ty)),
        );
        let ptr = self.payload_ptr(slot, &self.ty(sum_ty));
        self.gep(&ptr, &payload, &format!("0, {index}"), "")
    }

    pub(super) fn payload(&mut self, value: &Value, ty: &Type, variant: VariantId) -> Value {
        if self.ty(layout::fields(self.module.program, ty, variant)[0]) == UNIT {
            return self.unit();
        }
        let slot = self.spill(value);
        self.payload_field(&slot, ty, variant, 0)
    }
}
