//! Hash plans contain only direct, specialized calls, including Hasher.write.
use super::{Function, Type, UNIT, Value, layout};
use crate::checked::{CheckedArgument, FnId, HashPlan};

impl<'p> Function<'_, 'p> {
    pub(super) fn read_argument_at(&mut self, function: FnId, index: usize, ptr: &Value) -> Value {
        let param = &self.module.program.functions[function.0].params[index];
        if super::indirect(param) {
            ptr.clone()
        } else {
            self.load(ptr, &self.ty(&param.ty))
        }
    }

    pub(super) fn hash_at(&mut self, function: FnId, ptr: &Value, hasher: &Value) {
        let value = self.read_argument_at(function, 0, ptr);
        self.call(
            &format!("vero_fn_{}", function.0),
            &[value, hasher.clone()],
            UNIT,
        );
    }

    pub(super) fn hash(&mut self, plan: &HashPlan, args: &'p [CheckedArgument]) -> Option<Value> {
        let ty = &args[0].value.ty;
        let ptr = self.address(&args[0].value)?;
        let hasher = self.address(&args[1].value)?;
        match plan {
            HashPlan::Box(child) => {
                let data = self.load(&ptr, "!llvm.ptr");
                self.hash_at(*child, &data, &hasher);
            }
            HashPlan::Leaf(_)
                if args[1].value.ty == Type::NativeHasher && ty.integer_bounds().is_some() =>
            {
                // Both native targets are little-endian. Fold the same low-to-high
                // bytes as __vero_hash_write without materializing a byte span.
                // User-provided hashers still receive exactly one write below.
                let storage = layout::of(self.module.program, ty);
                let value = self.load(&ptr, &storage.ir);
                let value = self.extend(&value, "i64", false);
                let mut state = self.load(&hasher, "i64");
                let mask = self.int("i64", 255);
                let prime = self.int("i64", 0x100000001b3u64);
                for i in 0..storage.size {
                    let shift = self.int("i64", i * 8);
                    let byte = self.op("lshr", &value, &shift);
                    let byte = self.op("and", &byte, &mask);
                    let mixed = self.op("xor", &state, &byte);
                    state = self.op("mul", &mixed, &prime);
                }
                self.store(&hasher, &state);
            }
            HashPlan::Leaf(write) => {
                let bytes = match ty {
                    Type::Str => self.load(&ptr, layout::VIEW),
                    Type::Text => {
                        let owner = self.load(&ptr, "!llvm.ptr");
                        self.text_view(&owner)
                    }
                    Type::Bool => {
                        let bit = self.load(&ptr, "i1");
                        let byte = self.extend(&bit, "i8", false);
                        let ptr = self.spill(&byte);
                        let len = self.int("i64", 1);
                        self.view(&ptr, &len)
                    }
                    _ => {
                        let len = self.int("i64", layout::of(self.module.program, ty).size);
                        self.view(&ptr, &len)
                    }
                };
                self.call(&format!("vero_fn_{}", write.0), &[hasher, bytes], UNIT);
            }
            HashPlan::Fields(fields) => {
                for (i, &child) in fields.iter().enumerate() {
                    let field = self.gep(&ptr, &self.ty(ty), &format!("0, {i}"), "");
                    self.hash_at(child, &field, &hasher);
                }
            }
            HashPlan::Array(child) => {
                let Type::Array { elem, len } = ty else {
                    unreachable!()
                };
                let count = self.int("i64", len.array_length());
                self.counted(&count, |this, i| {
                    let field = this.element_ptr(&ptr, &this.ty(elem), &i);
                    this.hash_at(*child, &field, &hasher);
                });
            }
            HashPlan::Sum {
                tag_writer,
                variants,
            } => {
                let tag_ptr = self.gep(&ptr, &self.ty(ty), "0, 0", "");
                let tag = self.load(&tag_ptr, "i32");
                let len = self.int("i64", 4);
                let bytes = self.view(&tag_ptr, &len);
                self.call(
                    &format!("vero_fn_{}", tag_writer.0),
                    &[hasher.clone(), bytes],
                    UNIT,
                );
                let end = self.label();
                for (variant, children) in layout::variants(self.module.program, ty)
                    .into_iter()
                    .zip(variants)
                {
                    if children.is_empty() {
                        continue;
                    }
                    let yes = self.label();
                    let next = self.label();
                    let expected = self.int("i32", layout::tag(variant));
                    let matches = self.icmp("eq", &tag, &expected);
                    self.conditional(&matches, yes, next);
                    self.begin(yes);
                    for (i, &child) in children.iter().enumerate() {
                        let field = self.payload_field_ptr(&ptr, ty, variant, i);
                        self.hash_at(child, &field, &hasher);
                    }
                    self.jump(end);
                    self.begin(next);
                }
                self.jump(end);
                self.begin(end);
            }
        }
        Some(self.unit())
    }

    pub(super) fn hasher_write(&mut self, args: &'p [CheckedArgument]) -> Option<Value> {
        let hasher = self.address(&args[0].value)?;
        let bytes = self.expr(&args[1].value)?;
        let (ptr, len) = self.view_parts(&bytes);
        Some(self.call("__vero_hash_write", &[hasher, ptr, len], UNIT))
    }
}
