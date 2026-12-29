use super::runtime::*;
use super::*;
use crate::checked::VariantPayload;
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
        ir: LlvmType,
        done: usize,
    },
}

pub(super) enum Render {
    Entry { test: bool },
    Propagated,
    Report(Option<Value>),
}
impl ModuleEmitter<'_> {
    pub(super) fn render_error(
        &mut self,
        f: &mut LlvmFunction,
        bb: usize,
        ptr: &Value,
        ty: &Type,
        mode: Render,
    ) -> Result<usize> {
        let mut h = Host {
            module: self,
            f,
            bb,
            error: None,
        };
        let value = h.load(ptr, &h.ty(ty));
        match mode {
            Render::Entry { test } => {
                let buffer = h.call("__vero_debug_new", &[], PTR);
                h.debug(&Output::Diagnostic(buffer.clone()), &value, ty);
                if h.live() {
                    h.drop_ptr(ptr, ty);
                    h.call(
                        "__vero_debug_finish",
                        &[buffer, Value::int(32, test.into())],
                        UNIT,
                    );
                }
            }
            Render::Propagated => {
                h.report(&value, ty, None);
                h.drop_ptr(ptr, ty)
            }
            Render::Report(context) => h.report(&value, ty, context),
        }
        if let Some(e) = h.error {
            return Err(e);
        }
        Ok(h.bb)
    }
}
impl Host<'_, '_> {
    fn live(&self) -> bool {
        self.f.blocks[self.bb].terminator.is_none()
    }
    pub(super) fn report(&mut self, value: &Value, ty: &Type, context: Option<Value>) {
        let data = self.slot(&LlvmType::Array(
            REPORT_BYTES as u64,
            Box::new(LlvmType::I8),
        ));
        let zero = self.int(&LlvmType::I64, 0);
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
        let len = self.load(&used, &LlvmType::I64);
        self.call("__vero_report_finish", &[data, len], UNIT);
    }

    pub(super) fn debug_to(&mut self, write: FnId, args: &[Argument], ty: &Type) -> Option<Value> {
        let receiver = &args[0].value;
        let value = self.expr(receiver)?;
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
        if self.live() {
            self.jump(done);
        }
        self.begin(done);
        Some(self.load(&result, &ir))
    }

    fn fragment(&mut self, out: &Output, data: Value, len: Value) {
        match out {
            Output::Report { data: buffer, used } => {
                let start = self.load(used, &LlvmType::I64);
                let limit = self.int(&LlvmType::I64, (REPORT_BYTES - 1) as u64);
                let end = self.call(
                    "__vero_report_append",
                    &[buffer.clone(), start, limit, data, len],
                    &LlvmType::I64,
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
        let kind_val = self.int(&LlvmType::I32, kind);
        if let Output::Diagnostic(buffer) = out {
            self.call("__vero_debug_u64", &[buffer.clone(), bits, kind_val], UNIT);
            return;
        }
        let integer = kind < 3;
        let (symbol, storage) = if integer {
            (
                "__vero_format_integer",
                &LlvmType::Array(20, Box::new(LlvmType::I8)),
            )
        } else {
            (
                "__vero_format_float",
                &LlvmType::Array(512, Box::new(LlvmType::I8)),
            )
        };
        let slot = self.slot(storage);
        let result = self.call(symbol, &[slot.clone(), bits, kind_val], &LlvmType::I64);
        if integer {
            let ptr = self.element_ptr(&slot, &LlvmType::I8, &result);
            let end = self.int(&LlvmType::I64, 20);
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
        let zero = self.int(&LlvmType::I64, 0);
        let start = self.spill(&zero);
        let flush = |this: &mut Self, end: &Value| {
            let from = this.load(&start, &LlvmType::I64);
            let pending = this.icmp("ne", &from, end);
            let write = this.label();
            let next = this.label();
            this.conditional(&pending, write, next);
            this.begin(write);
            let bytes = this.element_ptr(&ptr, &LlvmType::I8, &from);
            let size = this.op("sub", end, &from);
            this.fragment(out, bytes, size);
            this.jump(next);
            this.begin(next);
        };
        self.counted(&len, |this, index| {
            let address = this.element_ptr(&ptr, &LlvmType::I8, &index);
            let byte = this.load(&address, &LlvmType::I8);
            let mut escape = this.zero(PTR);
            for (ch, text) in [
                (b'\n', "\\n"),
                (b'\r', "\\r"),
                (b'\t', "\\t"),
                (0, "\\0"),
                (b'\\', "\\\\"),
                (b'\"', "\\\""),
            ] {
                let code = this.int(&LlvmType::I8, ch);
                let matches = this.icmp("eq", &byte, &code);
                let (data, _) = this.module.llvm.intern_bytes(text.as_bytes());
                escape = this.select(&matches, &data, &escape);
            }
            let null = this.zero(PTR);
            let escaped = this.icmp("ne", &escape, &null);
            let yes = this.label();
            let next = this.label();
            this.conditional(&escaped, yes, next);
            this.begin(yes);
            flush(this, &index);
            let two = this.int(&LlvmType::I64, 2);
            this.fragment(out, escape, two);
            let one = this.int(&LlvmType::I64, 1);
            let from = this.op("add", &index, &one);
            this.store(&start, &from);
            this.jump(next);
            this.begin(next);
        });
        flush(self, &len);
        self.append(out, "\"");
    }

    fn append(&mut self, out: &Output, text: &str) {
        let (ptr, len) = self.module.llvm.intern_bytes(text.as_bytes());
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
                let empty = self.zero(PTR);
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
                let owner = self.load(&sink, PTR);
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
            Output::Diagnostic(_) => self.module.native.debug_hooks.get(&None),
            Output::Sink { write, .. } => self.module.native.debug_hooks.get(&Some(*write)),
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
                        self.cast("fpext", value, &LlvmType::Double)
                    } else {
                        value.clone()
                    };
                    let narrow = self.int(&LlvmType::I32, u8::from(narrow));
                    self.call("__vero_debug_f64", &[buffer.clone(), value, narrow], UNIT);
                } else if narrow {
                    let bits = self.cast("bitcast", value, &LlvmType::I32);
                    let bits = self.cast("zext", &bits, &LlvmType::I64);
                    self.debug_number(out, bits, 3);
                } else {
                    let bits = self.cast("bitcast", value, &LlvmType::I64);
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
                if !self.live() {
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
                    let map = self.extract(value, 0, &self.ty(&field.ty));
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
                if !self.live() {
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
                let len = self.int(&LlvmType::I64, n.array_length());
                self.debug_items(out, &ptr, &len, elem);
            }
            Type::Array { elem, len } => {
                let ptr = self.spill(value);
                let len = self.int(&LlvmType::I64, len.array_length());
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
                let address = self.cast("ptrtoint", value, &LlvmType::I64);
                self.debug_number(out, address, 0);
                self.append(out, ")");
            }
            _ => {
                let signed = ty.integer_bounds().is_some_and(|(min, _)| min < 0);
                let value = self.extend(value, &LlvmType::I64, signed);
                self.debug_number(out, value, i32::from(signed));
            }
        }
    }

    fn debug_table(&mut self, out: &Output, value: &Value, key: &Type, item: &Type, set: bool) {
        self.append(out, "{");
        let map = self.spill(value);
        let yes = self.boolean(true);
        let first = self.spill(&yes);
        self.visit_map(&map, key, item, |this, k, v| {
            let initial = this.load(&first, &LlvmType::I1);
            let render = this.label();
            let separator = this.label();
            this.conditional(&initial, render, separator);
            this.begin(separator);
            this.append(out, ", ");
            this.jump(render);
            this.begin(render);
            let no = this.boolean(false);
            this.store(&first, &no);
            let field = k;
            let value = this.load(&field, &this.ty(key));
            this.debug(out, &value, key);
            if !set {
                this.append(out, ": ");
                let field = v;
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
            if !self.live() {
                break;
            }
        }
    }

    fn debug_sum(&mut self, out: &Output, value: &Value, ty: &Type) {
        let slot = self.spill(value);
        let end = self.label();
        for variant in super::super::layout::variants(self.module.program, ty) {
            let fields = variant_fields(self.module.program, ty, variant);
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
                    |this, i, field_ty| {
                        let p = payload_ptr(
                            this.module.program,
                            this.f,
                            this.bb,
                            &slot,
                            ty,
                            variant,
                            i,
                        );
                        this.load(&p, &this.ty(field_ty))
                    },
                );
                if !self.live() {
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
            let zero = this.int(&LlvmType::I64, 0);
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
