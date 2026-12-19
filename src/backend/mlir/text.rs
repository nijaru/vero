use super::{FnId, Function, Span, Type, UNIT, Value, VariantId, layout};
use crate::checked::{BuiltinOp, CheckedArgument, IoErrorTag, TextOp};

const PTR: &str = "!llvm.ptr";

pub(super) const DECLARATIONS: &str = r#"  llvm.func @__vero_env_init(i32, !llvm.ptr)
  llvm.func @__vero_print_bytes(!llvm.ptr, i64) -> i32
  llvm.func @__vero_format_integer(!llvm.ptr, i64, i32) -> i64
  llvm.func @__vero_format_float(!llvm.ptr, i64, i32) -> i64
  llvm.func @__vero_text_view(!llvm.ptr, !llvm.ptr)
  llvm.func @__vero_text_retain(!llvm.ptr) -> !llvm.ptr
  llvm.func @__vero_text_release(!llvm.ptr)
  llvm.func @__vero_text_into_bytes(!llvm.ptr, !llvm.ptr) -> i32
  llvm.func @__vero_text_compact(!llvm.ptr, !llvm.ptr) -> i32
  llvm.func @__vero_builder_capacity(!llvm.ptr) -> i64
  llvm.func @__vero_builder_clear(!llvm.ptr)
  llvm.func @__vero_builder_reserve(!llvm.ptr, i64) -> i32
  llvm.func @__vero_ascii_case(!llvm.ptr, i64, i32) -> !llvm.ptr
  llvm.func @__vero_replace(!llvm.ptr, i64, !llvm.ptr, i64, !llvm.ptr, i64) -> !llvm.ptr
  llvm.func @__vero_builder_push(!llvm.ptr, !llvm.ptr, i64) -> i32
  llvm.func @__vero_fs_read(!llvm.ptr, i64, i64, i1, !llvm.ptr) -> i32
  llvm.func @__vero_format_radix(i64, i64, i32) -> !llvm.ptr
  llvm.func @__vero_utf8(!llvm.ptr, i64) -> i32
  llvm.func @__vero_parse_int(!llvm.ptr, i64, i64, i64, i32, !llvm.ptr) -> i32
  llvm.func @__vero_parse_f32(!llvm.ptr, i64, !llvm.ptr) -> i32
  llvm.func @__vero_parse_f64(!llvm.ptr, i64, !llvm.ptr) -> i32
  llvm.func @__vero_env_len() -> i64
  llvm.func @__vero_env_get(i64, i32, i32, !llvm.ptr) -> i32
  llvm.func @__vero_trim(!llvm.ptr, i64, i32, !llvm.ptr)
  llvm.func @__vero_text_find(!llvm.ptr, i64, !llvm.ptr, i64, i32) -> i64
  llvm.func @__vero_split_next(!llvm.ptr, i64, !llvm.ptr, i64, i32, i64, !llvm.ptr) -> i64
"#;

impl<'p> Function<'_, 'p> {
    pub(super) fn env_init(&mut self) {
        let argc = Value {
            name: "%argc".into(),
            ir: "i32".into(),
        };
        let argv = Value {
            name: "%argv".into(),
            ir: "!llvm.ptr".into(),
        };
        self.call("__vero_env_init", &[argc, argv], UNIT);
    }

    pub(super) fn print(&mut self, op: &BuiltinOp, args: &'p [CheckedArgument]) -> Option<Value> {
        use crate::checked::print_slot::{CONTINUATION, SINK, VALUE, WRITER};
        let BuiltinOp::Print {
            sink: Some(sink),
            write: Some(write),
            renders,
            ..
        } = op
        else {
            unreachable!()
        };
        let mut destination = None;
        let mut options = [None, None];
        let mut values = Vec::new();
        let mut methods = renders.iter();
        for arg in args {
            match arg.parameter {
                SINK => destination = Some(self.address(&arg.value)?),
                WRITER => {
                    let writer = self.address(&arg.value)?;
                    let adapter = self.zero(&self.ty(sink));
                    let adapter = self.insert(&adapter, 0, &writer);
                    destination = Some(self.spill(&adapter));
                }
                VALUE | CONTINUATION => {
                    let method = *methods.next().unwrap();
                    values.push((
                        arg.parameter == VALUE,
                        method,
                        self.format_argument(method, &arg.value)?,
                    ));
                }
                parameter => options[parameter] = Some(self.expr(&arg.value)?),
            }
        }
        let sink = destination.unwrap_or_else(|| {
            let stdout = self.zero(&self.ty(sink));
            self.spill(&stdout)
        });
        let [sep, end] = options.map(Option::unwrap);
        let ir = self.ty(&self.module.program.functions[write.0].call_type());
        let result = self.slot(&ir);
        let done = self.label();
        let render = |this: &mut Self, method, operands: &[Value]| {
            let outcome = this.call(&format!("vero_fn_{method}"), operands, &ir);
            this.store(&result, &outcome);
            let next = this.label();
            let accepted = this.tag_is(&outcome, VariantId::Ok);
            this.conditional(&accepted, next, done);
            this.begin(next);
        };
        for (i, (starts_value, method, value)) in values.into_iter().enumerate() {
            if i != 0 && starts_value {
                render(self, write.0, &[sink.clone(), sep.clone()]);
            }
            render(self, method.0, &[value, sink.clone()]);
        }
        let end = self.call(&format!("vero_fn_{}", write.0), &[sink, end], &ir);
        self.store(&result, &end);
        self.jump(done);
        self.begin(done);
        Some(self.load(&result, &ir))
    }

    fn format_argument(
        &mut self,
        method: FnId,
        expr: &'p crate::checked::CheckedExpr,
    ) -> Option<Value> {
        if super::indirect(&self.module.program.functions[method.0].params[0]) {
            self.address(expr)
        } else {
            self.read_operand(expr)
        }
    }

    pub(super) fn display_scalar(
        &mut self,
        write: FnId,
        args: &'p [CheckedArgument],
        ty: &Type,
    ) -> Option<Value> {
        let receiver = &args[0].value;
        let value = self.expr(receiver)?;
        let sink = self.address(&args[1].value)?;
        let view = match receiver.ty {
            Type::Str => value,
            Type::Text => self.text_view(&value),
            _ => self.format_number(&receiver.ty, &value),
        };
        Some(self.call(&format!("vero_fn_{}", write.0), &[sink, view], &self.ty(ty)))
    }

    pub(super) fn write_sink(
        &mut self,
        write: FnId,
        args: &'p [CheckedArgument],
        ty: &Type,
    ) -> Option<Value> {
        let adapter = self.expr(&args[0].value)?;
        let writer = self.extract(&adapter, 0, PTR);
        let text = self.expr(&args[1].value)?;
        Some(self.call(
            &format!("vero_fn_{}", write.0),
            &[writer, text],
            &self.ty(ty),
        ))
    }

    fn format_number(&mut self, ty: &Type, value: &Value) -> Value {
        let (bits, kind) = match ty {
            Type::F64 => (self.cast("bitcast", value, "i64"), 4),
            Type::F32 => {
                let bits = self.cast("bitcast", value, "i32");
                (self.cast("zext", &bits, "i64"), 3)
            }
            _ => {
                let signed = ty.integer_bounds().is_some_and(|(min, _)| min < 0);
                let bits = if value.ir == "i64" {
                    value.clone()
                } else {
                    self.cast(if signed { "sext" } else { "zext" }, value, "i64")
                };
                (
                    bits,
                    if *ty == Type::Bool {
                        2
                    } else {
                        i32::from(signed)
                    },
                )
            }
        };
        // u64::MAX and i64::MIN both fit in 20 decimal bytes including sign.
        let integer = kind < 3;
        let (symbol, storage) = if integer {
            ("__vero_format_integer", "!llvm.array<20 x i8>")
        } else {
            ("__vero_format_float", "!llvm.array<512 x i8>")
        };
        let slot = self.slot(storage);
        let kind = self.int("i32", kind);
        let result = self.value(
            "i64",
            format_args!(
                "llvm.call @{symbol}({}, {}, {}) \
             {{arg_attrs = [{{llvm.nocapture}}, {{}}, {{}}]}} : (!llvm.ptr, i64, i32) -> i64",
                slot.name, bits.name, kind.name,
            ),
        );
        if integer {
            // The initialized suffix is already in display order.
            let ptr = self.element_ptr(&slot, "i8", &result);
            let end = self.int("i64", 20);
            let len = self.op("sub", &end, &result);
            self.view(&ptr, &len)
        } else {
            self.view(&slot, &result)
        }
    }

    pub(super) fn interpolate(
        &mut self,
        renders: &[FnId],
        args: &'p [CheckedArgument],
        span: Span,
    ) -> Option<Value> {
        let null = self.zero(PTR);
        let slot = self.spill(&null);
        let owner = self.own_temporary(&slot, &Type::Text);
        for (&method, arg) in renders.iter().zip(args) {
            let value = self.format_argument(method, &arg.value)?;
            let result_ty = self.module.program.functions[method.0].call_type();
            let result = self.call(
                &format!("vero_fn_{}", method.0),
                &[value, slot.clone()],
                &self.ty(&result_ty),
            );
            let accepted = self.tag_is(&result, VariantId::Ok);
            self.require(&accepted, span, "text allocation refused");
        }
        self.relinquish(owner);
        Some(self.load(&slot, PTR))
    }

    fn require_text_success(&mut self, status: &Value, span: Span) {
        let zero = self.int("i32", 0);
        let accepted = self.icmp("eq", status, &zero);
        self.require(&accepted, span, "text allocation refused");
    }

    pub(super) fn text_view(&mut self, owner: &Value) -> Value {
        let slot = self.slot(layout::VIEW);
        self.call("__vero_text_view", &[owner.clone(), slot.clone()], UNIT);
        self.load(&slot, layout::VIEW)
    }

    fn enum_status(&mut self, ty: &Type, status: &Value) -> Value {
        let zero = self.zero(&self.ty(ty));
        let one = self.int("i32", 1);
        let tag = self.op("sub", status, &one);
        self.insert(&zero, 0, &tag)
    }

    fn text_result(
        &mut self,
        ty: &Type,
        status: &Value,
        success: impl FnOnce(&mut Self) -> Option<Value>,
    ) -> Option<Value> {
        let Type::Result { err, .. } = ty else {
            unreachable!()
        };
        let zero = self.int("i32", 0);
        let accepted = self.icmp("eq", status, &zero);
        self.choose(
            &accepted,
            &self.ty(ty),
            |this| {
                let payload = success(this);
                let fields = payload.into_iter().map(|v| (0, v)).collect::<Vec<_>>();
                Some(this.sum(ty, VariantId::Ok, &fields))
            },
            |this| {
                let error = this.enum_status(err, status);
                Some(this.sum(ty, VariantId::Err, &[(0, error)]))
            },
        )
    }

    pub(super) fn parse_number(
        &mut self,
        args: &'p [CheckedArgument],
        ty: &Type,
        span: Span,
    ) -> Option<Value> {
        let Type::Result { ok, .. } = ty else {
            unreachable!()
        };
        let values = self.intrinsic_operands(args)?;
        let (ptr, len) = self.view_parts(&values[0]);
        if matches!(**ok, Type::F32 | Type::F64) {
            let ir = self.ty(ok);
            let slot = self.slot(&ir);
            let status = self.call(
                &format!("__vero_parse_{ir}"),
                &[ptr, len, slot.clone()],
                "i32",
            );
            return self.text_result(ty, &status, |this| Some(this.load(&slot, &ir)));
        }
        let radix = values[1].clone();
        let low = self.int("i64", 2);
        let high = self.int("i64", 36);
        let lo = self.icmp("sge", &radix, &low);
        let hi = self.icmp("sle", &radix, &high);
        let valid = self.op("and", &lo, &hi);
        self.require(&valid, span, "integer parse radix must be in 2..=36");
        let (min, max) = ok.integer_bounds().unwrap();
        let max = self.int("i64", max);
        let signed = self.int("i32", i32::from(min < 0));
        let slot = self.slot("i64");
        let status = self.call(
            "__vero_parse_int",
            &[ptr, len, radix, max, signed, slot.clone()],
            "i32",
        );
        self.text_result(ty, &status, |this| {
            let n = this.load(&slot, "i64");
            let ir = this.ty(ok);
            Some(if ir == "i64" {
                n
            } else {
                this.cast("trunc", &n, &ir)
            })
        })
    }

    fn direction_mode(&mut self, reverse: &'p super::CheckedExpr) -> Option<Value> {
        let reverse = self.expr(reverse)?;
        let start = self.int("i32", 2);
        let end = self.int("i32", 3);
        Some(self.select(&reverse, &end, &start))
    }

    pub(super) fn text_operation(
        &mut self,
        op: TextOp,
        args: &'p [CheckedArgument],
        ty: &Type,
        span: Span,
    ) -> Option<Value> {
        use TextOp::*;
        let arg = |index: usize| &args[index].value;
        Some(match op {
            SinkStdout => {
                let text = self.expr(arg(1))?;
                let (ptr, len) = self.view_parts(&text);
                let status = self.call("__vero_print_bytes", &[ptr, len], "i32");
                return self.io_result(ty, &status, IoErrorTag::Write, |_| None);
            }
            Args => self.unit(),
            ArgsByteTraversal => self.zero(&self.ty(ty)),
            Split if args.len() == 3 => {
                // A fixed-width split retains the view, width and stride mode.
                let items = self.expr(arg(0))?;
                let size = self.expr(arg(1))?;
                let sliding = self.expr(arg(2))?;
                let zero = self.int("i64", 0);
                let positive = self.icmp("sgt", &size, &zero);
                self.require(&positive, span, "span group size must be positive");
                let cursor = self.zero(&self.ty(ty));
                let cursor = self.insert(&cursor, 0, &items);
                let cursor = self.insert(&cursor, 1, &size);
                self.insert(&cursor, 2, &sliding)
            }
            Lines | Split => {
                let item = self.expr(arg(0))?;
                let text = arg(0).ty == Type::Str;
                let (sep, mode) = if op == Lines {
                    let normalize = self.expr(arg(1))?;
                    let lf = self.int("i8", 1);
                    let crlf = self.int("i8", 3);
                    (
                        self.zero(if text { layout::VIEW } else { "i8" }),
                        self.select(&normalize, &crlf, &lf),
                    )
                } else if text {
                    let value = self.expr(arg(1))?;
                    let present = self.tag_is(&value, VariantId::Some);
                    let sep = self.choose(
                        &present,
                        layout::VIEW,
                        |this| {
                            let sep = this.payload(&value, &arg(1).ty, VariantId::Some);
                            let (_, len) = this.view_parts(&sep);
                            let zero = this.int("i64", 0);
                            let nonempty = this.icmp("ne", &len, &zero);
                            this.require(&nonempty, span, "split separator must not be empty");
                            Some(sep)
                        },
                        |this| Some(this.zero(layout::VIEW)),
                    )?;
                    let exact = self.int("i8", 0);
                    let whitespace = self.int("i8", 2);
                    (sep, self.select(&present, &exact, &whitespace))
                } else {
                    (self.expr(arg(1))?, self.int("i8", 0))
                };
                let result = self.zero(&self.ty(ty));
                let result = self.insert(&result, 0, &item);
                let result = self.insert(&result, 1, &sep);
                self.insert(&result, 2, &mode)
            }
            SplitNext => {
                let cursor = self.expr(arg(0))?;
                let index = self.expr(arg(1))?;
                let Type::Tuple(fields) = &arg(0).ty else {
                    unreachable!()
                };
                let text = self.extract(&cursor, 0, layout::VIEW);
                let (ptr, len) = self.view_parts(&text);
                let (sep, n) = if fields[1] == Type::Str {
                    let sep = self.extract(&cursor, 1, layout::VIEW);
                    self.view_parts(&sep)
                } else {
                    let sep = self.extract(&cursor, 1, "i8");
                    (self.spill(&sep), self.int("i64", 1))
                };
                let mode = self.extract(&cursor, 2, "i8");
                let mode = self.cast("zext", &mode, "i32");
                let slot = self.slot(layout::VIEW);
                let next = self.call(
                    "__vero_split_next",
                    &[ptr, len, sep, n, mode, index, slot.clone()],
                    "i64",
                );
                let stop = self.int("i64", -2);
                let present = self.icmp("ne", &next, &stop);
                let Type::Option(pair) = ty else {
                    unreachable!()
                };
                return self.choose(
                    &present,
                    &self.ty(ty),
                    |this| {
                        let part = this.load(&slot, layout::VIEW);
                        let tuple = this.zero(&this.ty(pair));
                        let tuple = this.insert(&tuple, 0, &part);
                        let tuple = this.insert(&tuple, 1, &next);
                        Some(this.sum(ty, VariantId::Some, &[(0, tuple)]))
                    },
                    |this| Some(this.sum(ty, VariantId::None, &[])),
                );
            }
            ArgsLen => self.call("__vero_env_len", &[], "i64"),
            ArgsGet | ArgsBytes | ArgsProgram | ArgsProgramBytes => {
                let program = matches!(op, ArgsProgram | ArgsProgramBytes);
                let validate = matches!(op, ArgsGet | ArgsProgram);
                let index = if program {
                    self.int("i64", 0)
                } else {
                    self.expr(arg(1))?
                };
                let p = self.int("i32", i32::from(program));
                let v = self.int("i32", i32::from(validate));
                let slot = self.slot(layout::VIEW);
                let status = self.call("__vero_env_get", &[index, p, v, slot.clone()], "i32");
                let option = if let Type::Result { ok, .. } = ty {
                    ok
                } else {
                    ty
                };
                let value = |this: &mut Self| {
                    let one = this.int("i32", 1);
                    let present = this.icmp("eq", &status, &one);
                    this.choose(
                        &present,
                        &this.ty(option),
                        |this| {
                            let view = this.load(&slot, layout::VIEW);
                            Some(this.sum(option, VariantId::Some, &[(0, view)]))
                        },
                        |this| Some(this.sum(option, VariantId::None, &[])),
                    )
                };
                if validate {
                    let two = self.int("i32", 2);
                    let invalid = self.icmp("eq", &status, &two);
                    let status = self.cast("zext", &invalid, "i32");
                    return self.text_result(ty, &status, value);
                }
                value(self)?
            }
            ReadFile | ReadText => {
                let io_path = self.expr(arg(0))?;
                let (ptr, len) = self.view_parts(&io_path);
                let max = self.expr(arg(1))?;
                let ir = if op == ReadFile { layout::LIST } else { PTR };
                let text = self.int("i1", i32::from(op == ReadText));
                let slot = self.slot(ir);
                let status = self.call(
                    "__vero_fs_read",
                    &[ptr, len, max, text, slot.clone()],
                    "i32",
                );
                return self.host_outcome(ty, &status, |this| Some(this.load(&slot, ir)));
            }
            FormatRadix => {
                let number = self.expr(arg(0))?;
                let radix = self.expr(arg(1))?;
                let signed = super::numeric::signed(&arg(0).ty);
                let bits = self.extend(&number, "i64", signed);
                let two = self.int("i64", 2);
                let thirty_six = self.int("i64", 36);
                let above = self.icmp("uge", &radix, &two);
                let below = self.icmp("ule", &radix, &thirty_six);
                let valid = self.op("and", &above, &below);
                self.require(&valid, span, "radix must be in 2..=36");
                let signed = self.int("i32", i32::from(signed));
                let buffer = self.call("__vero_format_radix", &[bits, radix, signed], PTR);
                let null = self.zero(PTR);
                let accepted = self.icmp("ne", &buffer, &null);
                self.require(&accepted, span, "text allocation refused");
                buffer
            }
            Validate => {
                let view = self.expr(arg(0))?;
                let (ptr, len) = self.view_parts(&view);
                let status = self.call("__vero_utf8", &[ptr, len], "i32");
                return self.text_result(ty, &status, |_| Some(view));
            }
            StrView => {
                let owner = self.read_operand(arg(0))?;
                self.text_view(&owner)
            }
            BuilderFinish => self.expr(arg(0))?,
            Compact => {
                let value = self.expr(arg(0))?;
                let slot = self.slot(PTR);
                let status = self.call("__vero_text_compact", &[value, slot.clone()], "i32");
                self.require_text_success(&status, span);
                self.load(&slot, PTR)
            }
            Retain | Release => {
                if op == Retain {
                    let owner = self.read_operand(arg(0))?;
                    self.call("__vero_text_retain", &[owner], PTR)
                } else {
                    let owner = self.expr(arg(0))?;
                    self.call("__vero_text_release", &[owner], UNIT)
                }
            }
            BuilderCapacity if *ty == Type::Int => {
                let buffer = self.read_operand(arg(0))?;
                self.call("__vero_builder_capacity", &[buffer], "i64")
            }
            BuilderCapacity if args.len() == 1 && *ty == Type::Void => {
                let buffer = self.expr(arg(0))?;
                self.call("__vero_builder_clear", &[buffer], UNIT)
            }
            BuilderCapacity => {
                // Construction reserves into an empty builder. Zero capacity
                // needs no allocation, including for the buffer header.
                let construct = args.len() == 1;
                let slot = if construct {
                    let empty = self.zero(PTR);
                    self.spill(&empty)
                } else {
                    self.address(arg(0))?
                };
                let n = self.expr(arg(args.len() - 1))?;
                let zero = self.int("i64", 0);
                let valid = self.icmp("sge", &n, &zero);
                self.require(&valid, span, "negative text capacity");
                let status = self.call("__vero_builder_reserve", &[slot.clone(), n], "i32");
                let result = |this: &mut Self| construct.then(|| this.load(&slot, PTR));
                if matches!(ty, Type::Result { .. }) {
                    return self.text_result(ty, &status, result);
                }
                self.require_text_success(&status, span);
                result(self).unwrap_or_else(|| self.unit())
            }
            From if args.len() > 1 => {
                let text = self.expr(arg(0))?;
                let (ptr, len) = self.view_parts(&text);
                let buffer = if args.len() == 2 {
                    let upper = self.expr(arg(1))?;
                    let upper = self.cast("zext", &upper, "i32");
                    self.call("__vero_ascii_case", &[ptr, len, upper], PTR)
                } else {
                    let from = self.expr(arg(1))?;
                    let to = self.expr(arg(2))?;
                    let (from, n) = self.view_parts(&from);
                    let (to, m) = self.view_parts(&to);
                    self.call("__vero_replace", &[ptr, len, from, n, to, m], PTR)
                };
                let null = self.zero(PTR);
                let accepted = self.icmp("ne", &buffer, &null);
                self.require(&accepted, span, "text allocation refused");
                buffer
            }
            BuilderAppend | BuilderTryAppend | From => {
                let (slot, str) = if op == From {
                    let null = self.zero(PTR);
                    (self.spill(&null), self.expr(arg(0))?)
                } else {
                    (self.address(arg(0))?, self.expr(arg(1))?)
                };
                let (ptr, len) = self.view_parts(&str);
                let status = self.call("__vero_builder_push", &[slot.clone(), ptr, len], "i32");
                if op == BuilderTryAppend {
                    return self.text_result(ty, &status, |_| None);
                }
                self.require_text_success(&status, span);
                if op == From {
                    self.load(&slot, PTR)
                } else {
                    self.unit()
                }
            }
            IntoBytes => {
                let owner = self.expr(arg(0))?;
                let slot = self.slot(layout::LIST);
                let status = self.call(
                    "__vero_text_into_bytes",
                    &[owner.clone(), slot.clone()],
                    "i32",
                );
                let zero = self.int("i32", 0);
                let accepted = self.icmp("eq", &status, &zero);
                let Type::Result { err, .. } = ty else {
                    unreachable!()
                };
                return self.choose(
                    &accepted,
                    &self.ty(ty),
                    |this| {
                        let bytes = this.load(&slot, layout::LIST);
                        Some(this.sum(ty, VariantId::Ok, &[(0, bytes)]))
                    },
                    |this| {
                        let error_ty = layout::field(this.module.program, err, 0);
                        let refused = this.enum_status(error_ty, &status);
                        let tuple = this.zero(&this.ty(err));
                        let tuple = this.insert(&tuple, 0, &refused);
                        let tuple = this.insert(&tuple, 1, &owner);
                        Some(this.sum(ty, VariantId::Err, &[(0, tuple)]))
                    },
                );
            }
            Trim | TrimAscii => {
                let text = self.expr(arg(0))?;
                let (ptr, len) = self.view_parts(&text);
                let mode = if args.len() == 2 {
                    self.direction_mode(arg(1))?
                } else {
                    self.int("i32", i32::from(op == TrimAscii))
                };
                let slot = self.slot(layout::VIEW);
                self.call("__vero_trim", &[ptr, len, mode, slot.clone()], UNIT);
                self.load(&slot, layout::VIEW)
            }
            StartsWith | EndsWith | Contains | StripPrefix | StripSuffix | SplitOnce => {
                let view = self.expr(arg(0))?;
                let sep = self.expr(arg(1))?;
                let (ptr, len) = self.view_parts(&view);
                let (needle, n) = if arg(1).ty == Type::Str {
                    self.view_parts(&sep)
                } else {
                    (self.spill(&sep), self.int("i64", 1))
                };
                let mode = match op {
                    StartsWith | StripPrefix => self.int("i32", 0),
                    EndsWith | StripSuffix => self.int("i32", 1),
                    SplitOnce if args.len() == 3 => self.direction_mode(arg(2))?,
                    _ => self.int("i32", 2),
                };
                let index = self.call(
                    "__vero_text_find",
                    &[ptr.clone(), len.clone(), needle, n.clone(), mode],
                    "i64",
                );
                let absent = self.int("i64", -1);
                let found = self.icmp("ne", &index, &absent);
                if *ty == Type::Bool {
                    return Some(found);
                }
                return self.choose(
                    &found,
                    &self.ty(ty),
                    |this| {
                        let payload = if matches!(ty, Type::Option(inner) if **inner == Type::Int) {
                            index.clone()
                        } else if op == StripSuffix {
                            this.view(&ptr, &index)
                        } else {
                            let after = this.op("add", &index, &n);
                            let rest_ptr = this.element_ptr(&ptr, "i8", &after);
                            let rest_len = this.op("sub", &len, &after);
                            let rest = this.view(&rest_ptr, &rest_len);
                            if op == StripPrefix {
                                rest
                            } else {
                                let Type::Option(pair) = ty else {
                                    unreachable!()
                                };
                                let before = this.view(&ptr, &index);
                                let pair = this.zero(&this.ty(pair));
                                let pair = this.insert(&pair, 0, &before);
                                this.insert(&pair, 1, &rest)
                            }
                        };
                        Some(this.sum(ty, VariantId::Some, &[(0, payload)]))
                    },
                    |this| Some(this.sum(ty, VariantId::None, &[])),
                );
            }
        })
    }
}
