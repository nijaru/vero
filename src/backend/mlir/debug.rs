use super::{FnId, Function, Module, Type, UNIT, Value, VariantId, layout, numeric};
use crate::checked::VariantPayload;

impl Module<'_> {
    pub(super) fn main(&mut self, id: FnId) {
        let function = &self.program.functions[id.0];
        let ty = function.call_type();
        let mut emit = Function::new(self, Type::I32);
        emit.env_init();
        let result = emit.call(&format!("vero_fn_{}", id.0), &[], &emit.ty(&ty));
        let exit_code = if function.result_header_err.is_some() {
            emit.entry_result(&result, &ty, false)
        } else {
            emit.exit_code(&result)
        };
        emit.ret(&exit_code);
        emit.finish_abi("@main", "%argc: i32, %argv: !llvm.ptr");
    }

    pub(super) fn test_harness(&mut self, tests: &[usize]) {
        self.functions
            .push_str("  llvm.func @__vero_test_enable_faults()\n");
        for &index in tests {
            let test = &self.program.tests[index];
            let ret = match &test.err_ty {
                Some(err) => Type::result(Type::Void, err.clone()),
                None => Type::Void,
            };
            let mut emit = Function::new(self, ret);
            emit.locals(super::DropBody::Test(index), &test.locals, &[], &[]);
            emit.block(&test.body);
            emit.finish(&format!("internal @vero_test_{index}"), &[]);
        }
        let mut emit = Function::new(self, Type::I32);
        emit.env_init();
        emit.call("__vero_test_enable_faults", &[], UNIT);
        let index = emit.call("__vero_test_index", &[], "i64");
        for (i, &test) in tests.iter().enumerate() {
            let expected = emit.int("i64", i);
            let selected = emit.icmp("eq", &index, &expected);
            let yes = emit.label();
            let next = emit.label();
            emit.conditional(&selected, yes, next);
            emit.begin(yes);
            let symbol = format!("vero_test_{test}");
            let code = if let Some(err) = &emit.module.program.tests[test].err_ty {
                let ty = Type::result(Type::Void, err.clone());
                let result = emit.call(&symbol, &[], &emit.ty(&ty));
                emit.entry_result(&result, &ty, true)
            } else {
                emit.call(&symbol, &[], UNIT);
                emit.confirm_pass();
                emit.int("i32", 0)
            };
            emit.ret(&code);
            emit.begin(next);
        }
        let code = emit.int("i32", 2);
        emit.ret(&code);
        emit.finish_abi("@main", "%argc: i32, %argv: !llvm.ptr");
    }
}

impl Function<'_, '_> {
    fn exit_code(&mut self, value: &Value) -> Value {
        if value.ir == UNIT {
            self.int("i32", 0)
        } else {
            self.cast("trunc", value, "i32")
        }
    }

    fn confirm_pass(&mut self) {
        let status = self.int("i32", 0);
        let ptr = self.zero("!llvm.ptr");
        let len = self.int("i64", 0);
        self.call("__vero_test_confirm", &[status, ptr, len], UNIT);
    }

    fn entry_result(&mut self, value: &Value, ty: &Type, test: bool) -> Value {
        let Type::Result { err, .. } = ty else {
            unreachable!()
        };
        let success = self.tag_is(value, VariantId::Ok);
        self.choose(
            &success,
            "i32",
            |this| {
                let ok = this.payload(value, ty, VariantId::Ok);
                if test {
                    this.confirm_pass();
                }
                Some(this.exit_code(&ok))
            },
            |this| {
                let error = this.payload(value, ty, VariantId::Err);
                let buffer = this.call("__vero_debug_new", &[], "!llvm.ptr");
                this.debug(&buffer, &error, err);
                if !this.live {
                    return None;
                }
                this.drop_value(&error, err);
                let test = this.int("i32", u8::from(test));
                this.call("__vero_debug_finish", &[buffer, test], UNIT);
                Some(this.int("i32", 1))
            },
        )
        .unwrap()
    }

    fn append(&mut self, out: &Value, text: &str) {
        let (ptr, len) = self.bytes(text.as_bytes());
        self.call("__vero_debug_append", &[out.clone(), ptr, len], UNIT);
    }

    fn debug(&mut self, out: &Value, value: &Value, ty: &Type) {
        match ty {
            Type::Void => self.append(out, "()"),
            Type::Never => self.unreachable(),
            Type::Bool => {
                let yes = self.label();
                let no = self.label();
                let end = self.label();
                self.conditional(value, yes, no);
                self.begin(yes);
                self.append(out, "true");
                self.jump(end);
                self.begin(no);
                self.append(out, "false");
                self.jump(end);
                self.begin(end);
            }
            Type::Str | Type::Text => {
                let view = if *ty == Type::Text {
                    self.text_view(value)
                } else {
                    value.clone()
                };
                let (ptr, len) = self.view_parts(&view);
                self.call("__vero_debug_str", &[out.clone(), ptr, len], UNIT);
            }
            Type::F32 | Type::F64 => {
                let narrow = *ty == Type::F32;
                let value = if narrow {
                    self.cast("fpext", value, "f64")
                } else {
                    value.clone()
                };
                let narrow = self.int("i32", u8::from(narrow));
                self.call("__vero_debug_f64", &[out.clone(), value, narrow], UNIT);
            }
            Type::Box(elem) if !matches!(**elem, Type::Dyn(_)) => {
                self.append(out, "Box(");
                let inner = self.load(value, &self.ty(elem));
                self.debug(out, &inner, elem);
                self.append(out, ")");
            }
            Type::Tuple(types) => {
                self.append(out, "(");
                self.debug_fields(out, types.iter().map(|ty| (None, ty)), |this, i, ty| {
                    this.extract(value, i, &this.ty(ty))
                });
                if !self.live {
                    return;
                }
                if types.len() == 1 {
                    self.append(out, ",");
                }
                self.append(out, ")");
            }
            Type::Struct(id, _) => {
                let record = &self.module.program.structs[id.0];
                self.append(out, &record.name);
                self.append(out, " { ");
                self.debug_fields(
                    out,
                    record
                        .fields
                        .iter()
                        .map(|field| (Some(field.name.as_str()), &field.ty)),
                    |this, i, ty| this.extract(value, i, &this.ty(ty)),
                );
                if !self.live {
                    return;
                }
                self.append(out, " }");
            }
            Type::Result { .. } | Type::Enum(..) | Type::Option(_) => {
                self.debug_sum(out, value, ty)
            }
            Type::NumericError => self.append(out, "NumericError"),
            Type::SliceError => self.append(out, "SliceError"),
            Type::Simd(_, _) | Type::Mask(_) => {
                let (elem, n) = match ty {
                    Type::Simd(elem, n) => (elem.as_ref(), n),
                    Type::Mask(n) => (&Type::Bool, n),
                    _ => unreachable!(),
                };
                let ptr = self.spill(value);
                let len = self.int("i64", n.array_length());
                self.debug_items(out, &ptr, &len, elem);
            }
            Type::Array { elem, len } => {
                let ptr = self.spill(value);
                let len = self.int("i64", len.array_length());
                self.debug_items(out, &ptr, &len, elem);
            }
            Type::Span(elem) | Type::MutSpan(elem) => {
                let (ptr, len) = self.view_parts(value);
                self.debug_items(out, &ptr, &len, elem);
            }
            Type::Range(_) => unreachable!("range does not implement Debug"),
            Type::RawPtr(..) => {
                self.append(out, "ptr(");
                let address = self.cast("ptrtoint", value, "i64");
                let unsigned = self.int("i32", 0);
                self.call("__vero_debug_u64", &[out.clone(), address, unsigned], UNIT);
                self.append(out, ")");
            }
            _ => {
                let signed = numeric::signed(ty);
                let value = self.extend(value, "i64", signed);
                let signed = self.int("i32", u8::from(signed));
                self.call("__vero_debug_u64", &[out.clone(), value, signed], UNIT);
            }
        }
    }

    fn debug_fields<'a>(
        &mut self,
        out: &Value,
        fields: impl Iterator<Item = (Option<&'a str>, &'a Type)>,
        field: impl Fn(&mut Self, usize, &Type) -> Value,
    ) {
        for (i, (label, ty)) in fields.enumerate() {
            if i > 0 {
                self.append(out, ", ");
            }
            if let Some(label) = label {
                self.append(out, label);
                self.append(out, ": ");
            }
            let value = field(self, i, ty);
            self.debug(out, &value, ty);
            if !self.live {
                break;
            }
        }
    }

    fn debug_sum(&mut self, out: &Value, value: &Value, ty: &Type) {
        let slot = self.spill(value);
        let end = self.label();
        for variant in layout::variants(self.module.program, ty) {
            let fields = layout::fields(self.module.program, ty, variant);
            if fields.contains(&&Type::Never) {
                continue;
            }
            let yes = self.label();
            let no = self.label();
            let matches = self.tag_is(value, variant);
            self.conditional(&matches, yes, no);
            self.begin(yes);
            let (name, named) = match variant {
                VariantId::None => ("None", None),
                VariantId::Some => ("Some", None),
                VariantId::Ok => ("Ok", None),
                VariantId::Err => ("Err", None),
                VariantId::Enum(id, index) => {
                    let variant = &self.module.program.enums[id.0].variants[index];
                    let named = match &variant.payload {
                        VariantPayload::Record(fields) => Some(fields.as_slice()),
                        _ => None,
                    };
                    (variant.name.as_str(), named)
                }
            };
            self.append(out, name);
            if !fields.is_empty() {
                self.append(out, if named.is_some() { " { " } else { "(" });
                self.debug_fields(
                    out,
                    fields
                        .into_iter()
                        .enumerate()
                        .map(|(i, ty)| (named.map(|fields| fields[i].name.as_str()), ty)),
                    |this, i, _| this.payload_field(&slot, ty, variant, i),
                );
                if !self.live {
                    self.begin(no);
                    continue;
                }
                self.append(out, if named.is_some() { " }" } else { ")" });
            }
            self.jump(end);
            self.begin(no);
        }
        self.unreachable();
        self.begin(end);
    }

    fn debug_items(&mut self, out: &Value, ptr: &Value, len: &Value, elem: &Type) {
        self.append(out, "[");
        self.counted(len, |this, index| {
            let zero = this.int("i64", 0);
            let first = this.icmp("eq", &index, &zero);
            let item = this.label();
            let separator = this.label();
            this.conditional(&first, item, separator);
            this.begin(separator);
            this.append(out, ", ");
            this.jump(item);
            this.begin(item);
            let ptr = this.element_ptr(ptr, &this.ty(elem), &index);
            let value = this.load(&ptr, &this.ty(elem));
            this.debug(out, &value, elem);
        });
        self.append(out, "]");
    }
}
