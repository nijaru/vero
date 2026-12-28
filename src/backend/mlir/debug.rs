use super::{FnId, Function, Module, Type, UNIT, Value, VariantId, layout, numeric};
use crate::checked::{CheckedArgument, VariantPayload};

// Reserve one byte for the final newline.
const REPORT_BYTES: usize = 1024;

// Entry diagnostics and Debug.debug walk the same checked shape.
// A sink returns its first error directly, without buffering the whole value.
enum Output {
    Diagnostic(Value),
    Report {
        data: Value,
        used: Value,
    },
    Sink {
        ptr: Value,
        write: FnId,
        result: Value,
        ir: String,
        done: usize,
    },
}

impl Module<'_> {
    pub(super) fn main(&mut self, id: FnId) {
        let function = &self.program.functions[id.0];
        let ty = function.call_type();
        self.entry_caps.include(&self.functions);
        let mut emit = Function::new(self, Type::I32);
        emit.call("__vero_io_init", &[], UNIT);
        if emit.module.entry_caps.env {
            emit.env_init();
        }
        let result = emit.call_fn(id, &[], &emit.ty(&ty));
        let exit_code = if function.result_header_err.is_some() {
            emit.entry_result(&result, &ty, false)
        } else {
            emit.exit_code(&result)
        };
        let code = if emit.module.entry_caps.report {
            let status = emit.call("__vero_report_status", &[], "i32");
            let zero = emit.int("i32", 0);
            let success = emit.icmp("eq", &exit_code, &zero);
            emit.select(&success, &status, &exit_code)
        } else {
            exit_code
        };
        emit.ret(&code);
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
        self.entry_caps.include(&self.functions);
        let mut emit = Function::new(self, Type::I32);
        emit.call("__vero_io_init", &[], UNIT);
        if emit.module.entry_caps.env {
            emit.env_init();
        }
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

impl<'p> Function<'_, 'p> {
    pub(super) fn report(&mut self, value: &Value, ty: &Type, context: Option<Value>) {
        let data = self.slot(&format!("!llvm.array<{REPORT_BYTES} x i8>"));
        let zero = self.int("i64", 0);
        let used = self.spill(&zero);
        let out = Output::Report {
            data: data.clone(),
            used: used.clone(),
        };
        self.debug(&out, value, ty);
        if let Some(context) = context {
            let (ptr, len) = self.view_parts(&context);
            let present = self.icmp("ne", &len, &zero);
            let write = self.label();
            let done = self.label();
            self.conditional(&present, write, done);
            self.begin(write);
            self.append(&out, ": ");
            self.fragment(&out, ptr, len);
            self.jump(done);
            self.begin(done);
        }
        let len = self.load(&used, "i64");
        self.call("__vero_report_finish", &[data, len], UNIT);
    }

    pub(super) fn debug_to(
        &mut self,
        write: FnId,
        args: &'p [CheckedArgument],
        ty: &Type,
    ) -> Option<Value> {
        let receiver = &args[0].value;
        let value = self.read_operand(receiver)?;
        let ptr = self.address(&args[1].value)?;
        let ir = self.ty(ty);
        let result = self.slot(&ir);
        let done = self.label();
        let out = Output::Sink {
            ptr,
            write,
            result: result.clone(),
            ir: ir.clone(),
            done,
        };
        self.debug(&out, &value, &receiver.ty);
        if self.live {
            self.jump(done);
        }
        self.begin(done);
        Some(self.load(&result, &ir))
    }

    fn fragment(&mut self, out: &Output, data: Value, len: Value) {
        match out {
            Output::Report { data: buffer, used } => {
                let start = self.load(used, "i64");
                let limit = self.int("i64", REPORT_BYTES - 1);
                let end = self.call(
                    "__vero_report_append",
                    &[buffer.clone(), start, limit, data, len],
                    "i64",
                );
                self.store(used, &end);
            }
            Output::Diagnostic(buffer) => {
                self.call("__vero_debug_append", &[buffer.clone(), data, len], UNIT);
            }
            Output::Sink {
                ptr,
                write,
                result,
                ir,
                done,
            } => {
                let view = self.view(&data, &len);
                let outcome = self.call_fn(*write, &[ptr.clone(), view], ir);
                self.sink_result(result, &outcome, *done);
            }
        }
    }

    fn sink_result(&mut self, result: &Value, outcome: &Value, done: usize) {
        self.store(result, outcome);
        let success = self.tag_is(outcome, VariantId::Ok);
        let next = self.label();
        self.conditional(&success, next, done);
        self.begin(next);
    }

    fn debug_number(&mut self, out: &Output, bits: Value, kind: i32) {
        let kind_val = self.int("i32", kind);
        if let Output::Diagnostic(buffer) = out {
            self.call("__vero_debug_u64", &[buffer.clone(), bits, kind_val], UNIT);
            return;
        }
        let integer = kind < 3;
        let (symbol, storage) = if integer {
            ("__vero_format_integer", "!llvm.array<20 x i8>")
        } else {
            ("__vero_format_float", "!llvm.array<512 x i8>")
        };
        let slot = self.slot(storage);
        let result = self.call(symbol, &[slot.clone(), bits, kind_val], "i64");
        if integer {
            let ptr = self.element_ptr(&slot, "i8", &result);
            let end = self.int("i64", 20);
            let len = self.op("sub", &end, &result);
            self.fragment(out, ptr, len);
        } else {
            self.fragment(out, slot, result);
        }
    }

    fn debug_string(&mut self, out: &Output, ptr: Value, len: Value) {
        if let Output::Diagnostic(buffer) = out {
            self.call("__vero_debug_str", &[buffer.clone(), ptr, len], UNIT);
            return;
        }
        self.append(out, "\"");
        // Split only at ASCII escapes: every submitted fragment is UTF-8.
        let zero = self.int("i64", 0);
        let start = self.spill(&zero);
        let flush = |this: &mut Self, end: &Value| {
            let from = this.load(&start, "i64");
            let pending = this.icmp("ne", &from, end);
            let write = this.label();
            let next = this.label();
            this.conditional(&pending, write, next);
            this.begin(write);
            let bytes = this.element_ptr(&ptr, "i8", &from);
            let size = this.op("sub", end, &from);
            this.fragment(out, bytes, size);
            this.jump(next);
            this.begin(next);
        };
        self.counted(&len, |this, index| {
            let address = this.element_ptr(&ptr, "i8", &index);
            let byte = this.load(&address, "i8");
            let mut escape = this.zero("!llvm.ptr");
            for (ch, text) in [
                (b'\n', "\\n"),
                (b'\r', "\\r"),
                (b'\t', "\\t"),
                (0, "\\0"),
                (b'\\', "\\\\"),
                (b'\"', "\\\""),
            ] {
                let code = this.int("i8", ch);
                let matches = this.icmp("eq", &byte, &code);
                let (data, _) = this.bytes(text.as_bytes());
                escape = this.select(&matches, &data, &escape);
            }
            let null = this.zero("!llvm.ptr");
            let escaped = this.icmp("ne", &escape, &null);
            let yes = this.label();
            let next = this.label();
            this.conditional(&escaped, yes, next);
            this.begin(yes);
            flush(this, &index);
            let two = this.int("i64", 2);
            this.fragment(out, escape, two);
            let one = this.int("i64", 1);
            let from = this.op("add", &index, &one);
            this.store(&start, &from);
            this.jump(next);
            this.begin(next);
        });
        flush(self, &len);
        self.append(out, "\"");
    }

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
                this.debug(&Output::Diagnostic(buffer.clone()), &error, err);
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

    fn append(&mut self, out: &Output, text: &str) {
        let (ptr, len) = self.bytes(text.as_bytes());
        self.fragment(out, ptr, len);
    }

    fn custom_debug(&mut self, out: &Output, value: &Value, hook: FnId) {
        let function = &self.module.program.functions[hook.0];
        let receiver = if super::indirect(&function.params[0]) {
            self.spill(value)
        } else {
            value.clone()
        };
        let sink = match out {
            Output::Report { .. } => unreachable!(),
            Output::Sink { ptr, .. } => ptr.clone(),
            Output::Diagnostic(_) => {
                let empty = self.zero("!llvm.ptr");
                self.spill(&empty)
            }
        };
        let ir = self.ty(&function.call_type());
        let outcome = self.call_fn(hook, &[receiver, sink.clone()], &ir);
        match out {
            Output::Report { .. } => unreachable!(),
            Output::Sink { result, done, .. } => self.sink_result(result, &outcome, *done),
            Output::Diagnostic(_) => {
                let success = self.tag_is(&outcome, VariantId::Ok);
                // The generic formatter writes into a private TextBuilder. Do
                // not publish partial output or fall back to private fields.
                self.require(&success, function.span, "error formatting failed");
                let owner = self.load(&sink, "!llvm.ptr");
                let text = self.text_view(&owner);
                let (data, len) = self.view_parts(&text);
                self.fragment(out, data, len);
                self.drop_ptr(&sink, &Type::TextBuilder);
            }
        }
    }

    fn debug(&mut self, out: &Output, value: &Value, ty: &Type) {
        let hooks = match out {
            Output::Report { .. } => None,
            Output::Diagnostic(_) => self.module.debug_hooks.get(&None),
            Output::Sink { write, .. } => self.module.debug_hooks.get(&Some(*write)),
        };
        if let Some(&hook) = hooks.and_then(|hooks| hooks.get(ty)) {
            return self.custom_debug(out, value, hook);
        }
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
            Type::Str | Type::Text if matches!(out, Output::Report { .. }) => {
                self.append(out, "<text>")
            }
            Type::Str | Type::Text => {
                let view = if *ty == Type::Text {
                    self.text_view(value)
                } else {
                    value.clone()
                };
                let (ptr, len) = self.view_parts(&view);
                self.debug_string(out, ptr, len);
            }
            Type::F32 | Type::F64 => {
                let narrow = *ty == Type::F32;
                if let Output::Diagnostic(buffer) = out {
                    let value = if narrow {
                        self.cast("fpext", value, "f64")
                    } else {
                        value.clone()
                    };
                    let narrow = self.int("i32", u8::from(narrow));
                    self.call("__vero_debug_f64", &[buffer.clone(), value, narrow], UNIT);
                } else if narrow {
                    let bits = self.cast("bitcast", value, "i32");
                    let bits = self.cast("zext", &bits, "i64");
                    self.debug_number(out, bits, 3);
                } else {
                    let bits = self.cast("bitcast", value, "i64");
                    self.debug_number(out, bits, 4);
                }
            }
            Type::Box(elem) if !matches!(**elem, Type::Dyn(_) | Type::Callable(_)) => {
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
                if let [field] = record.fields.as_slice()
                    && field.name == "$map"
                    && let Type::Map { key, value: item } = &field.ty
                {
                    let map = self.extract(value, 0, layout::MAP);
                    self.debug_table(out, &map, key, item, true);
                    return;
                }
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
            Type::Map { key, value: item } => self.debug_table(out, value, key, item, false),
            Type::List(elem) | Type::Span(elem) | Type::MutSpan(elem) => {
                let (ptr, len) = self.view_parts(value);
                self.debug_items(out, &ptr, &len, elem);
            }
            Type::Range(_) => unreachable!("range does not implement Debug"),
            Type::RawPtr(..) => {
                self.append(out, "ptr(");
                let address = self.cast("ptrtoint", value, "i64");
                self.debug_number(out, address, 0);
                self.append(out, ")");
            }
            _ => {
                let signed = numeric::signed(ty);
                let value = self.extend(value, "i64", signed);
                self.debug_number(out, value, i32::from(signed));
            }
        }
    }

    fn debug_table(&mut self, out: &Output, value: &Value, key: &Type, item: &Type, set: bool) {
        self.append(out, "{");
        let map = self.spill(value);
        let table = self.map_table(&map);
        let slots = self.map_slots(key, item);
        let yes = self.boolean(true);
        let first = self.spill(&yes);
        self.map_visit_occupied(&table, &slots, |this, slot, _| {
            let initial = this.load(&first, "i1");
            let render = this.label();
            let separator = this.label();
            this.conditional(&initial, render, separator);
            this.begin(separator);
            this.append(out, ", ");
            this.jump(render);
            this.begin(render);
            let no = this.boolean(false);
            this.store(&first, &no);
            let field = this.map_slot_field(&slot, &slots, super::map::KEY);
            let value = this.load(&field, &this.ty(key));
            this.debug(out, &value, key);
            if !set {
                this.append(out, ": ");
                let field = this.map_slot_field(&slot, &slots, super::map::VALUE);
                let value = this.load(&field, &this.ty(item));
                this.debug(out, &value, item);
            }
        });
        self.append(out, "}");
    }

    fn debug_fields<'a>(
        &mut self,
        out: &Output,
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

    fn debug_sum(&mut self, out: &Output, value: &Value, ty: &Type) {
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

    fn debug_items(&mut self, out: &Output, ptr: &Value, len: &Value, elem: &Type) {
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
