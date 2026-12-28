//! Entry diagnostics use Debug hooks. Propagated reports use the bounded,
//! allocation-free runtime sink, which deliberately redacts text.
use super::*;
use LlvmType::{Ptr, Void};
const I32: LlvmType = LlvmType::I32;
const I64: LlvmType = LlvmType::I64;

struct Output<'m, 'p> {
    module: &'m mut ModuleEmitter<'p>,
    f: &'m mut LlvmFunction,
    bb: usize,
    buffer: LlvmVal,
    used: Option<LlvmVal>,
}

impl ModuleEmitter<'_> {
    pub(super) fn render_error(
        &mut self,
        f: &mut LlvmFunction,
        bb: usize,
        ptr: &LlvmVal,
        ty: &Type,
        diagnostic: bool,
    ) -> Result<usize> {
        let (buffer, used) = if diagnostic {
            self.llvm.declare("__vero_debug_new", Ptr, vec![], "");
            (f.call(bb, "@__vero_debug_new", &[], Ptr), None)
        } else {
            let used = f.alloca(&I64);
            f.store(bb, &LlvmVal::int(64, 0), &used);
            (
                f.alloca(&LlvmType::Array(1024, Box::new(LlvmType::I8))),
                Some(used),
            )
        };
        let mut out = Output {
            module: self,
            f,
            bb,
            buffer,
            used,
        };
        out.value(ptr, ty)?;
        if let Some(used) = &out.used {
            let len = out.f.load(out.bb, used, I64);
            out.runtime("__vero_report_finish", &[out.buffer.clone(), len], Void);
            out.module.drop_ptr(out.f, out.bb, ptr, ty)?;
        } else {
            out.module.drop_ptr(out.f, out.bb, ptr, ty)?;
            out.runtime(
                "__vero_debug_finish",
                &[out.buffer.clone(), LlvmVal::int(32, 0)],
                Void,
            );
        }
        Ok(out.bb)
    }
}

impl Output<'_, '_> {
    fn runtime(&mut self, name: &str, args: &[LlvmVal], ret: LlvmType) -> LlvmVal {
        self.module.llvm.declare(
            name,
            ret.clone(),
            args.iter().map(|v| v.ty.clone()).collect(),
            "",
        );
        self.f.call(self.bb, &format!("@{name}"), args, ret)
    }
    fn fragment(&mut self, ptr: LlvmVal, len: LlvmVal) {
        if let Some(used) = self.used.clone() {
            let start = self.f.load(self.bb, &used, I64);
            let end = self.runtime(
                "__vero_report_append",
                &[self.buffer.clone(), start, LlvmVal::int(64, 1023), ptr, len],
                I64,
            );
            self.f.store(self.bb, &end, &used);
        } else {
            self.runtime(
                "__vero_debug_append",
                &[self.buffer.clone(), ptr, len],
                Void,
            );
        }
    }
    fn append(&mut self, text: &str) {
        let (ptr, len) = self.module.llvm.intern_bytes(text.as_bytes());
        self.fragment(ptr, len);
    }
    fn text(&mut self, owner: &LlvmVal, quoted: bool) {
        let view = layout_of(self.module.program, &Type::Str).ty;
        let slot = self.f.alloca(&view);
        self.runtime("__vero_text_view", &[owner.clone(), slot.clone()], Void);
        let s = self.f.load(self.bb, &slot, view);
        self.string(&s, quoted);
    }
    fn string(&mut self, s: &LlvmVal, quoted: bool) {
        let ptr = self.f.extractvalue(self.bb, s, 0, Ptr);
        let len = self.f.extractvalue(self.bb, s, 1, I64);
        if quoted {
            self.runtime("__vero_debug_str", &[self.buffer.clone(), ptr, len], Void);
        } else {
            self.fragment(ptr, len);
        }
    }
    fn custom(&mut self, id: FnId, ptr: &LlvmVal, value: LlvmVal) -> Result<()> {
        let func = &self.module.program.functions[id.0];
        let receiver = if indirect(&func.params[0]) {
            ptr.clone()
        } else {
            value
        };
        let sink = self.f.alloca(&Ptr);
        self.f.store(self.bb, &LlvmVal::null_ptr(), &sink);
        let result = self.f.call(
            self.bb,
            &format!("@vero_fn_{}", id.0),
            &[receiver, sink.clone()],
            layout_of(self.module.program, &func.call_type()).ty,
        );
        let tag = self.f.extractvalue(self.bb, &result, 0, I32);
        let ok = self.f.icmp(self.bb, "eq", &tag, &LlvmVal::int(32, 0));
        let success = self.f.add_fresh_block("formatted");
        let fail = self.f.add_fresh_block("format_error");
        self.f.cond_br(
            self.bb,
            &ok,
            &self.f.blocks[success].label.clone(),
            &self.f.blocks[fail].label.clone(),
        );
        self.module
            .trap(self.f, fail, func.span, "error formatting failed");
        self.bb = success;
        let owner = self.f.load(self.bb, &sink, Ptr);
        self.text(&owner, false);
        self.module
            .drop_ptr(self.f, self.bb, &sink, &Type::TextBuilder)
    }
    fn value(&mut self, ptr: &LlvmVal, ty: &Type) -> Result<()> {
        let program = self.module.program;
        let ir = layout_of(program, ty).ty;
        let v = if ir.has_abi_slot() {
            self.f.load(self.bb, ptr, ir.clone())
        } else {
            LlvmVal::zero(ir.clone())
        };
        if self.used.is_none()
            && let Some(&id) = self
                .module
                .native
                .debug_hooks
                .get(&None)
                .and_then(|hooks| hooks.get(ty))
        {
            return self.custom(id, ptr, v);
        }
        match ty {
            Type::Void => self.append("()"),
            Type::Str | Type::Text if self.used.is_some() => self.append("<text>"),
            Type::Text => self.text(&v, true),
            Type::Str => self.string(&v, true),
            Type::Bool => {
                let (a, n) = self.module.llvm.intern_bytes(b"true");
                let (b, m) = self.module.llvm.intern_bytes(b"false");
                let p = self.f.select(self.bb, &v, &a, &b);
                let len = self.f.select(self.bb, &v, &n, &m);
                self.fragment(p, len);
            }
            Type::Enum(..) | Type::Result { .. } | Type::Option(_) => {
                let entry = self.bb;
                let done = self.f.add_fresh_block("sum_end");
                let end = self.f.blocks[done].label.clone();
                let tag = self.f.load(entry, ptr, I32);
                let mut cases = Vec::new();
                for variant in super::super::layout::variants(program, ty) {
                    let fields = variant_fields(program, ty, variant);
                    if fields.contains(&&Type::Never) {
                        continue;
                    }
                    self.bb = self.f.add_fresh_block("sum_variant");
                    cases.push((variant_tag(variant), self.f.blocks[self.bb].label.clone()));
                    let (name, named) = match variant {
                        VariantId::Some => ("Some", None),
                        VariantId::None => ("None", None),
                        VariantId::Ok => ("Ok", None),
                        VariantId::Err => ("Err", None),
                        VariantId::Enum(id, i) => {
                            let item = &program.enums[id.0].variants[i];
                            let names = match &item.payload {
                                crate::checked::VariantPayload::Record(fields) => Some(fields),
                                _ => None,
                            };
                            (item.name.as_str(), names)
                        }
                    };
                    self.append(name);
                    if !fields.is_empty() {
                        self.append(if named.is_some() { " { " } else { "(" });
                        for (i, field) in fields.iter().enumerate() {
                            if i > 0 {
                                self.append(", ");
                            }
                            if let Some(names) = named {
                                self.append(&names[i].name);
                                self.append(": ");
                            }
                            let child = payload_ptr(program, self.f, self.bb, ptr, ty, variant, i);
                            self.value(&child, field)?;
                        }
                        self.append(if named.is_some() { " }" } else { ")" });
                    }
                    self.f.br(self.bb, &end);
                }
                self.f.switch_i32(entry, &tag, &end, &cases);
                self.bb = done;
            }
            Type::F32 | Type::F64 => {
                let narrow = *ty == Type::F32;
                if self.used.is_some() {
                    let bits = if narrow {
                        let bits = self.f.cast(self.bb, "bitcast", &v, I32);
                        self.f.cast(self.bb, "zext", &bits, I64)
                    } else {
                        self.f.cast(self.bb, "bitcast", &v, I64)
                    };
                    let ptr = self.f.alloca(&LlvmType::Array(512, Box::new(LlvmType::I8)));
                    let len = self.runtime(
                        "__vero_format_float",
                        &[
                            ptr.clone(),
                            bits,
                            LlvmVal::int(32, if narrow { 3 } else { 4 }),
                        ],
                        I64,
                    );
                    self.fragment(ptr, len);
                } else {
                    let num = if narrow {
                        self.f.cast(self.bb, "fpext", &v, LlvmType::Double)
                    } else {
                        v
                    };
                    self.runtime(
                        "__vero_debug_f64",
                        &[self.buffer.clone(), num, LlvmVal::int(32, narrow.into())],
                        Void,
                    );
                }
            }
            Type::NumericError => self.append("NumericError"),
            Type::SliceError => self.append("SliceError"),
            Type::Struct(id, _) => {
                let record = &program.structs[id.0];
                self.append(&record.name);
                self.append(" { ");
                for (i, field) in record.fields.iter().enumerate() {
                    if i > 0 {
                        self.append(", ");
                    }
                    self.append(&field.name);
                    self.append(": ");
                    let p = self.f.gep_struct_field(self.bb, &ir, ptr, i);
                    self.value(&p, &field.ty)?;
                }
                self.append(" }");
            }
            Type::Tuple(fields) => {
                self.append("(");
                for (i, t) in fields.iter().enumerate() {
                    if i > 0 {
                        self.append(", ");
                    }
                    let p = self.f.gep_struct_field(self.bb, &ir, ptr, i);
                    self.value(&p, t)?;
                }
                if fields.len() == 1 {
                    self.append(",");
                }
                self.append(")");
            }
            _ if ty.integer_layout().is_some() => {
                let (signed, width) = ty.integer_layout().unwrap();
                let bits = if width == 64 {
                    v
                } else {
                    self.f
                        .cast(self.bb, if signed { "sext" } else { "zext" }, &v, I64)
                };
                let kind = LlvmVal::int(32, signed.into());
                if self.used.is_some() {
                    let slot = self.f.alloca(&LlvmType::Array(20, Box::new(LlvmType::I8)));
                    let offset =
                        self.runtime("__vero_format_integer", &[slot.clone(), bits, kind], I64);
                    let ptr = self.f.gep_elem(self.bb, &LlvmType::I8, &slot, &offset);
                    let len = self.f.binop(self.bb, "sub", &LlvmVal::int(64, 20), &offset);
                    self.fragment(ptr, len);
                } else {
                    self.runtime("__vero_debug_u64", &[self.buffer.clone(), bits, kind], Void);
                }
            }
            _ => {
                return Err(Diagnostic::invalid(
                    "V0900",
                    format!("unsupported error rendering: {ty:?}"),
                ));
            }
        }
        Ok(())
    }
}
