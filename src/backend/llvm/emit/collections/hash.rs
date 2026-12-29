//! Hash plans contain only direct, specialized calls, including Hasher.write.
use super::*;
use crate::checked::{FnId, HashPlan};

impl Cursor<'_, '_> {
    pub(super) fn read_argument_at(&mut self, function: FnId, index: usize, ptr: &Value) -> Value {
        let param = &self.module.program.functions[function.0].params[index];
        if super::indirect(param) {
            ptr.clone()
        } else {
            self.load(ptr, self.ty(&param.ty))
        }
    }

    pub(super) fn hash_at(&mut self, function: FnId, ptr: &Value, hasher: &Value) {
        let value = self.read_argument_at(function, 0, ptr);
        self.call_fn(function, &[value, hasher.clone()], UNIT);
    }

    pub(super) fn hash(&mut self, plan: &HashPlan, args: &[Argument]) -> Option<Value> {
        let ty = &args[0].ty;
        let ptr = args[0].ptr.clone();
        let hasher = args[1].ptr.clone();
        match plan {
            HashPlan::Box(child) => {
                let data = self.load(&ptr, PTR);
                self.hash_at(*child, &data, &hasher);
            }
            HashPlan::Leaf(_)
                if args[1].ty == Type::NativeHasher && ty.integer_bounds().is_some() =>
            {
                // Both native targets are little-endian. Fold the same low-to-high
                // bytes as __vero_hash_write without materializing a byte span.
                // User-provided hashers still receive exactly one write below.
                let storage = layout_of(self.module.program, ty);
                let value = self.load(&ptr, &storage.ty);
                let value = self.cast("zext", &value, LlvmType::I64);
                let mut state = self.load(&hasher, LlvmType::I64);
                let mask = Value::int(64, i128::from(255));
                let prime = Value::int(64, i128::from(0x100000001b3u64));
                for i in 0..storage.size {
                    let shift = Value::int(64, i128::from(i * 8));
                    let byte = self.op("lshr", &value, &shift);
                    let byte = self.op("and", &byte, &mask);
                    let mixed = self.op("xor", &state, &byte);
                    state = self.op("mul", &mixed, &prime);
                }
                self.store(&hasher, &state);
            }
            HashPlan::Leaf(write) => {
                let bytes = match ty {
                    Type::Str => self.load(&ptr, self.ty(&Type::Str)),
                    Type::Text => {
                        let owner = self.load(&ptr, PTR);
                        self.text_view(&owner)
                    }
                    Type::Bool => {
                        let bit = self.load(&ptr, LlvmType::I1);
                        let byte = self.cast("zext", &bit, LlvmType::I8);
                        let ptr = self.spill(&byte);
                        let len = Value::int(64, i128::from(1));
                        self.view(&ptr, &len)
                    }
                    _ => {
                        let len =
                            Value::int(64, i128::from(layout_of(self.module.program, ty).size));
                        self.view(&ptr, &len)
                    }
                };
                self.call_fn(*write, &[hasher, bytes], UNIT);
            }
            HashPlan::Fields(fields) => {
                for (i, &child) in fields.iter().enumerate() {
                    let field = self.field(&ptr, &self.ty(ty), i);
                    self.hash_at(child, &field, &hasher);
                }
            }
            HashPlan::Array(child) => {
                let Type::Array { elem, len } = ty else {
                    unreachable!()
                };
                let count = Value::int(64, i128::from(len.array_length()));
                self.counted(&count, |this, i| {
                    let field = this.element_ptr(&ptr, &this.ty(elem), &i);
                    this.hash_at(*child, &field, &hasher);
                });
            }
            HashPlan::Sum {
                tag_writer,
                variants,
            } => {
                let tag_ptr = self.field(&ptr, &self.ty(ty), 0);
                let tag = self.load(&tag_ptr, LlvmType::I32);
                let len = Value::int(64, i128::from(4));
                let bytes = self.view(&tag_ptr, &len);
                self.call_fn(*tag_writer, &[hasher.clone(), bytes], UNIT);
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
                    let expected = Value::int(32, i128::from(variant_tag(variant)));
                    let matches = self.icmp("eq", &tag, &expected);
                    self.conditional(&matches, yes, next);
                    self.begin(yes);
                    for (i, &child) in children.iter().enumerate() {
                        let field =
                            payload_ptr(self.module.program, self.f, self.bb, &ptr, ty, variant, i);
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

    pub(super) fn hasher_write(&mut self, args: &[Argument]) -> Option<Value> {
        let hasher = args[0].ptr.clone();
        let bytes = self.value(&args[1]);
        let (ptr, len) = self.view_parts(&bytes);
        Some(self.call("__vero_hash_write", &[hasher, ptr, len], UNIT))
    }
}
