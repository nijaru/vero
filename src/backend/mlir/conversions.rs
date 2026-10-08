use super::{Emitter, Value};
use crate::ir::{BuiltinVariant, ConversionPolicy, IntegerType, NumericType, Ty};

impl Emitter<'_, '_> {
    pub(super) fn numeric_conversion(
        &mut self,
        destination: NumericType,
        policy: ConversionPolicy,
        input: &Value,
    ) -> Value {
        match destination {
            NumericType::Float(kind) => self.float_conversion(kind, policy, input),
            NumericType::Integer(kind) if matches!(input.ty, Ty::Float(_)) => {
                self.float_to_integer(kind, policy, input)
            }
            NumericType::Integer(kind) => self.integer_conversion(kind, policy, input),
        }
    }

    fn integer_conversion(
        &mut self,
        destination: IntegerType,
        policy: ConversionPolicy,
        input: &Value,
    ) -> Value {
        let source = input.ty.integer().expect("integer conversion input");
        let value = self.load(input);
        if policy == ConversionPolicy::Wrapping {
            let value = self.integer_cast(&value, source, destination);
            return self.materialize(&Ty::Integer(destination), &value);
        }
        // Internal i128 compares mathematical values without losing the U64
        // high bit. This is lowering, not an exposed primitive or runtime ABI.
        let extension = if source.signed() { "extsi" } else { "extui" };
        let wide = self.op(format!(
            "arith.{extension} {value} : i{} to i128",
            source.width()
        ));
        let min = self.op(format!("arith.constant {} : i128", destination.min()));
        let max = self.op(format!("arith.constant {} : i128", destination.max()));
        let below = self.op(format!("arith.cmpi slt, {wide}, {min} : i128"));
        let above = self.op(format!("arith.cmpi sgt, {wide}, {max} : i128"));
        let failed = self.op(format!("arith.ori {below}, {above} : i1"));
        let wide = if policy == ConversionPolicy::Saturating {
            let lower = self.op(format!("arith.select {below}, {min}, {wide} : i128"));
            self.op(format!("arith.select {above}, {max}, {lower} : i128"))
        } else {
            wide
        };
        if policy == ConversionPolicy::Checked {
            self.trap_if(&failed, 9);
        }
        // Integer truncation is always defined, even on the error path. The
        // failed Result branch never publishes its unrepresentable payload.
        let value = self.op(format!(
            "arith.trunci {wide} : i128 to i{}",
            destination.width()
        ));
        if policy == ConversionPolicy::Try {
            let error = self.constant(BuiltinVariant::OutOfRange.number() as i64);
            self.numeric_result(&Ty::Integer(destination), &value, &failed, &error)
        } else {
            self.materialize(&Ty::Integer(destination), &value)
        }
    }
}
