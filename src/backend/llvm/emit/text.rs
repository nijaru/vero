use super::runtime::*;
use super::*;
use crate::checked::TextOp;
impl Host<'_, '_> {
    pub(super) fn display_scalar(
        &mut self,
        write: FnId,
        args: &[Argument],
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
        Some(self.call_fn(write, &[sink, view], &self.ty(ty)))
    }

    pub(super) fn write_sink(
        &mut self,
        write: FnId,
        args: &[Argument],
        ty: &Type,
    ) -> Option<Value> {
        let adapter = self.expr(&args[0].value)?;
        let writer = self.extract(&adapter, 0, PTR);
        let text = self.expr(&args[1].value)?;
        Some(self.call_fn(write, &[writer, text], &self.ty(ty)))
    }

    fn format_number(&mut self, ty: &Type, value: &Value) -> Value {
        let (bits, kind) = match ty {
            Type::F64 => (self.cast("bitcast", value, &LlvmType::I64), 4),
            Type::F32 => {
                let bits = self.cast("bitcast", value, &LlvmType::I32);
                (self.cast("zext", &bits, &LlvmType::I64), 3)
            }
            _ => {
                let signed = ty.integer_bounds().is_some_and(|(min, _)| min < 0);
                let bits = if value.ty == LlvmType::I64 {
                    value.clone()
                } else {
                    self.cast(if signed { "sext" } else { "zext" }, value, &LlvmType::I64)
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
        let kind = self.int(&LlvmType::I32, kind);
        let result = self.call(symbol, &[slot.clone(), bits, kind], &LlvmType::I64);
        if integer {
            // The initialized suffix is already in display order.
            let ptr = self.element_ptr(&slot, &LlvmType::I8, &result);
            let end = self.int(&LlvmType::I64, 20);
            let len = self.op("sub", &end, &result);
            self.view(&ptr, &len)
        } else {
            self.view(&slot, &result)
        }
    }

    pub(super) fn text_view(&mut self, owner: &Value) -> Value {
        let slot = self.slot(&view_ty());
        self.call("__vero_text_view", &[owner.clone(), slot.clone()], UNIT);
        self.load(&slot, &view_ty())
    }

    fn enum_status(&mut self, ty: &Type, status: &Value) -> Value {
        let zero = self.zero(&self.ty(ty));
        let one = self.int(&LlvmType::I32, 1);
        let tag = self.op("sub", status, &one);
        self.insert(&zero, 0, &tag)
    }

    fn owned_text_result(&mut self, ty: &Type, buffer: Value) -> Option<Value> {
        let null = self.zero(PTR);
        let failed = self.icmp("eq", &buffer, &null);
        let status = self.cast("zext", &failed, &LlvmType::I32);
        self.text_result(ty, &status, |_| Some(buffer))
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
        let zero = self.int(&LlvmType::I32, 0);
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
        args: &[Argument],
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
                if **ok == Type::F32 {
                    "__vero_parse_f32"
                } else {
                    "__vero_parse_f64"
                },
                &[ptr, len, slot.clone()],
                &LlvmType::I32,
            );
            return self.text_result(ty, &status, |this| Some(this.load(&slot, &ir)));
        }
        let radix = values[1].clone();
        let low = self.int(&LlvmType::I64, 2);
        let high = self.int(&LlvmType::I64, 36);
        let lo = self.icmp("sge", &radix, &low);
        let hi = self.icmp("sle", &radix, &high);
        let valid = self.op("and", &lo, &hi);
        self.require(&valid, span, "integer parse radix must be in 2..=36");
        let (min, max) = ok.integer_bounds().unwrap();
        let max = self.int(&LlvmType::I64, max);
        let signed = self.int(&LlvmType::I32, i32::from(min < 0));
        let slot = self.slot(&LlvmType::I64);
        let status = self.call(
            "__vero_parse_int",
            &[ptr, len, radix, max, signed, slot.clone()],
            &LlvmType::I32,
        );
        self.text_result(ty, &status, |this| {
            let n = this.load(&slot, &LlvmType::I64);
            let ir = this.ty(ok);
            Some(if ir == LlvmType::I64 {
                n
            } else {
                this.cast("trunc", &n, &ir)
            })
        })
    }

    fn direction_mode(&mut self, reverse: &Operand) -> Option<Value> {
        let reverse = self.expr(reverse)?;
        let start = self.int(&LlvmType::I32, 2);
        let end = self.int(&LlvmType::I32, 3);
        Some(self.select(&reverse, &end, &start))
    }

    pub(super) fn text_operation(
        &mut self,
        op: TextOp,
        args: &[Argument],
        ty: &Type,
        span: Span,
    ) -> Option<Value> {
        use TextOp::*;
        let arg = |index: usize| &args[index].value;
        Some(match op {
            Args => self.unit(),
            ArgsByteTraversal => self.zero(&self.ty(ty)),
            Split if args.len() == 3 => {
                // A fixed-width split retains the view, width and stride mode.
                let items = self.expr(arg(0))?;
                let size = self.expr(arg(1))?;
                let sliding = self.expr(arg(2))?;
                let zero = self.int(&LlvmType::I64, 0);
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
                    let lf = self.int(&LlvmType::I8, 1);
                    let crlf = self.int(&LlvmType::I8, 3);
                    (
                        Value::zero(if text { view_ty() } else { LlvmType::I8 }),
                        self.select(&normalize, &crlf, &lf),
                    )
                } else if text {
                    let value = self.expr(arg(1))?;
                    let present = self.tag_is(&value, VariantId::Some);
                    let sep = self.choose(
                        &present,
                        &view_ty(),
                        |this| {
                            let sep = this.payload(&value, &arg(1).ty, VariantId::Some);
                            let (_, len) = this.view_parts(&sep);
                            let zero = this.int(&LlvmType::I64, 0);
                            let nonempty = this.icmp("ne", &len, &zero);
                            this.require(&nonempty, span, "split separator must not be empty");
                            Some(sep)
                        },
                        |this| Some(this.zero(&view_ty())),
                    )?;
                    let exact = self.int(&LlvmType::I8, 0);
                    let whitespace = self.int(&LlvmType::I8, 2);
                    (sep, self.select(&present, &exact, &whitespace))
                } else {
                    (self.expr(arg(1))?, self.int(&LlvmType::I8, 0))
                };
                let result = self.zero(&self.ty(ty));
                let result = self.insert(&result, 0, &item);
                let result = self.insert(&result, 1, &sep);
                self.insert(&result, 2, &mode)
            }
            SplitNext => {
                let cursor = self.expr(arg(0))?;
                let index = self.expr(arg(1))?;
                let text = self.extract(&cursor, 0, &view_ty());
                let (ptr, len) = self.view_parts(&text);
                let (sep, n) = if field_type(self.module.program, &arg(0).ty, 1) == Type::Str {
                    let sep = self.extract(&cursor, 1, &view_ty());
                    self.view_parts(&sep)
                } else {
                    let sep = self.extract(&cursor, 1, &LlvmType::I8);
                    (self.spill(&sep), self.int(&LlvmType::I64, 1))
                };
                let mode = self.extract(&cursor, 2, &LlvmType::I8);
                let mode = self.cast("zext", &mode, &LlvmType::I32);
                let slot = self.slot(&view_ty());
                let next = self.call(
                    "__vero_split_next",
                    &[ptr, len, sep, n, mode, index, slot.clone()],
                    &LlvmType::I64,
                );
                let stop = self.int(&LlvmType::I64, -2);
                let present = self.icmp("ne", &next, &stop);
                let Type::Option(pair) = ty else {
                    unreachable!()
                };
                return self.choose(
                    &present,
                    &self.ty(ty),
                    |this| {
                        let part = this.load(&slot, &view_ty());
                        let tuple = this.zero(&this.ty(pair));
                        let tuple = this.insert(&tuple, 0, &part);
                        let tuple = this.insert(&tuple, 1, &next);
                        Some(this.sum(ty, VariantId::Some, &[(0, tuple)]))
                    },
                    |this| Some(this.sum(ty, VariantId::None, &[])),
                );
            }
            ArgsLen => self.call("__vero_env_len", &[], &LlvmType::I64),
            ArgsGet | ArgsBytes | ArgsProgram | ArgsProgramBytes => {
                let program = matches!(op, ArgsProgram | ArgsProgramBytes);
                let validate = matches!(op, ArgsGet | ArgsProgram);
                let index = if program {
                    self.int(&LlvmType::I64, 0)
                } else {
                    self.expr(arg(1))?
                };
                let p = self.int(&LlvmType::I32, i32::from(program));
                let v = self.int(&LlvmType::I32, i32::from(validate));
                let slot = self.slot(&view_ty());
                let status = self.call(
                    "__vero_env_get",
                    &[index, p, v, slot.clone()],
                    &LlvmType::I32,
                );
                let option = if let Type::Result { ok, .. } = ty {
                    ok
                } else {
                    ty
                };
                let value = |this: &mut Self| {
                    let one = this.int(&LlvmType::I32, 1);
                    let present = this.icmp("eq", &status, &one);
                    this.choose(
                        &present,
                        &this.ty(option),
                        |this| {
                            let view = this.load(&slot, &view_ty());
                            Some(this.sum(option, VariantId::Some, &[(0, view)]))
                        },
                        |this| Some(this.sum(option, VariantId::None, &[])),
                    )
                };
                if validate {
                    let two = self.int(&LlvmType::I32, 2);
                    let invalid = self.icmp("eq", &status, &two);
                    let status = self.cast("zext", &invalid, &LlvmType::I32);
                    return self.text_result(ty, &status, value);
                }
                value(self)?
            }
            ReadFile | ReadText => {
                let io_path = self.expr(arg(0))?;
                let (ptr, len) = self.view_parts(&io_path);
                let max = self.expr(arg(1))?;
                let ir = if op == ReadFile { &list_ty() } else { PTR };
                let text = self.int(&LlvmType::I1, i32::from(op == ReadText));
                let slot = self.slot(ir);
                let status = self.call(
                    "__vero_fs_read",
                    &[ptr, len, max, text, slot.clone()],
                    &LlvmType::I32,
                );
                return self.host_outcome(ty, &status, |this| Some(this.load(&slot, ir)));
            }
            FormatRadix => {
                let number = self.expr(arg(0))?;
                let radix = self.expr(arg(1))?;
                let signed = arg(0).ty.integer_bounds().is_some_and(|(min, _)| min < 0);
                let bits = self.extend(&number, &LlvmType::I64, signed);
                let two = self.int(&LlvmType::I64, 2);
                let thirty_six = self.int(&LlvmType::I64, 36);
                let above = self.icmp("uge", &radix, &two);
                let below = self.icmp("ule", &radix, &thirty_six);
                let valid = self.op("and", &above, &below);
                self.require(&valid, span, "radix must be in 2..=36");
                let signed = self.int(&LlvmType::I32, i32::from(signed));
                let buffer = self.call("__vero_format_radix", &[bits, radix, signed], PTR);
                return self.owned_text_result(ty, buffer);
            }
            Validate => {
                let view = self.expr(arg(0))?;
                let (ptr, len) = self.view_parts(&view);
                let status = self.call("__vero_utf8", &[ptr, len], &LlvmType::I32);
                return self.text_result(ty, &status, |_| Some(view));
            }
            StrView => {
                let owner = self.expr(arg(0))?;
                self.text_view(&owner)
            }
            BuilderFinish => self.expr(arg(0))?,
            Compact => {
                // The runtime replaces the handle only after the copy succeeds.
                let slot = self.address(arg(0))?;
                let value = self.load(&slot, PTR);
                let status = self.call("__vero_text_compact", &[value, slot], &LlvmType::I32);
                return self.text_result(ty, &status, |_| None);
            }
            Retain | Release => {
                if op == Retain {
                    let owner = self.expr(arg(0))?;
                    self.call("__vero_text_retain", &[owner], PTR)
                } else {
                    let owner = self.expr(arg(0))?;
                    self.call("__vero_text_release", &[owner], UNIT)
                }
            }
            BuilderCapacity if args.is_empty() => self.zero(PTR),
            BuilderCapacity if *ty == Type::Int => {
                let buffer = self.expr(arg(0))?;
                self.call("__vero_builder_capacity", &[buffer], &LlvmType::I64)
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
                let zero = self.int(&LlvmType::I64, 0);
                let valid = self.icmp("sge", &n, &zero);
                self.require(&valid, span, "negative text capacity");
                let status =
                    self.call("__vero_builder_reserve", &[slot.clone(), n], &LlvmType::I32);
                let result = |this: &mut Self| construct.then(|| this.load(&slot, PTR));
                return self.text_result(ty, &status, result);
            }
            AsciiCase | Replace => {
                let text = self.expr(arg(0))?;
                let (ptr, len) = self.view_parts(&text);
                let buffer = if op == AsciiCase {
                    let upper = self.expr(arg(1))?;
                    let upper = self.cast("zext", &upper, &LlvmType::I32);
                    self.call("__vero_ascii_case", &[ptr, len, upper], PTR)
                } else {
                    let from = self.expr(arg(1))?;
                    let to = self.expr(arg(2))?;
                    let (from, n) = self.view_parts(&from);
                    let (to, m) = self.view_parts(&to);
                    self.call("__vero_replace", &[ptr, len, from, n, to, m], PTR)
                };
                return self.owned_text_result(ty, buffer);
            }
            BuilderAppend => {
                let slot = self.address(arg(0))?;
                let text = self.expr(arg(1))?;
                let (ptr, len) = self.view_parts(&text);
                let status = self.call("__vero_builder_push", &[slot, ptr, len], &LlvmType::I32);
                return self.text_result(ty, &status, |_| None);
            }
            IntoBytes => {
                let owner = self.expr(arg(0))?;
                let slot = self.slot(&list_ty());
                let status = self.call(
                    "__vero_text_into_bytes",
                    &[owner.clone(), slot.clone()],
                    &LlvmType::I32,
                );
                let zero = self.int(&LlvmType::I32, 0);
                let accepted = self.icmp("eq", &status, &zero);
                let Type::Result { err, .. } = ty else {
                    unreachable!()
                };
                return self.choose(
                    &accepted,
                    &self.ty(ty),
                    |this| {
                        let bytes = this.load(&slot, &list_ty());
                        Some(this.sum(ty, VariantId::Ok, &[(0, bytes)]))
                    },
                    |this| {
                        let error_ty = &field_type(this.module.program, err, 0);
                        let refused = this.enum_status(error_ty, &status);
                        let tuple = this.zero(&this.ty(err));
                        let tuple = this.insert(&tuple, 0, &refused);
                        let tuple = this.insert(&tuple, 1, &owner);
                        Some(this.sum(ty, VariantId::Err, &[(0, tuple)]))
                    },
                );
            }
            Trim => {
                let text = self.expr(arg(0))?;
                let (ptr, len) = self.view_parts(&text);
                let start = self.expr(arg(1))?;
                let end = self.expr(arg(2))?;
                let ascii = self.expr(arg(3))?;
                let zero = self.int(&LlvmType::I32, 0);
                let one = self.int(&LlvmType::I32, 1);
                let two = self.int(&LlvmType::I32, 2);
                let four = self.int(&LlvmType::I32, 4);
                let b0 = self.select(&start, &one, &zero);
                let b1 = self.select(&end, &two, &zero);
                let b2 = self.select(&ascii, &four, &zero);
                let mode = self.op("or", &b0, &b1);
                let mode = self.op("or", &mode, &b2);
                let slot = self.slot(&view_ty());
                self.call("__vero_trim", &[ptr, len, mode, slot.clone()], UNIT);
                self.load(&slot, &view_ty())
            }
            StartsWith | EndsWith | Contains | StripPrefix | StripSuffix | SplitOnce => {
                let view = self.expr(arg(0))?;
                let sep = self.expr(arg(1))?;
                let (ptr, len) = self.view_parts(&view);
                let (needle, n) = if arg(1).ty == Type::Str
                    || matches!(&arg(1).ty, Type::Span(inner) if **inner == Type::U8)
                {
                    self.view_parts(&sep)
                } else {
                    (self.spill(&sep), self.int(&LlvmType::I64, 1))
                };
                let mode = match op {
                    StartsWith | StripPrefix => self.int(&LlvmType::I32, 0),
                    EndsWith | StripSuffix => self.int(&LlvmType::I32, 1),
                    SplitOnce if args.len() == 3 => self.direction_mode(arg(2))?,
                    _ => self.int(&LlvmType::I32, 2),
                };
                let index = self.call(
                    "__vero_text_find",
                    &[ptr.clone(), len.clone(), needle, n.clone(), mode],
                    &LlvmType::I64,
                );
                let absent = self.int(&LlvmType::I64, -1);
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
                            let rest_ptr = this.element_ptr(&ptr, &LlvmType::I8, &after);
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

impl FnEmitter<'_, '_> {
    pub(super) fn print(
        &mut self,
        cur: &mut usize,
        op: &BuiltinOp,
        args: &[crate::mir::CallArg],
    ) -> Result<Option<Value>> {
        match op {
            BuiltinOp::Print {
                sink: Some(sink_ty),
                write: Some(write_fn),
                renders,
            } => {
                use crate::checked::print_slot::{CONTINUATION, SINK, VALUE, WRITER};
                let mut destination = None;
                let mut options = [None, None];
                let mut values = Vec::new();
                let mut methods = renders.iter();
                for arg in args {
                    match arg.parameter {
                        SINK => destination = Some(self.val(arg.value)),
                        WRITER => {
                            let writer_ptr = self.val(arg.value);
                            let adapter_ty = layout_of(self.module.program, sink_ty).ty;
                            let adapter = self.func.insertvalue(
                                *cur,
                                &LlvmVal::zero(adapter_ty.clone()),
                                &writer_ptr,
                                0,
                            );
                            let slot = self.func.alloca(&adapter_ty);
                            self.func.store(*cur, &adapter, &slot);
                            destination = Some(slot);
                        }
                        VALUE | CONTINUATION => {
                            let method = *methods.next().unwrap();
                            let param = &self.module.program.functions[method.0].params[0];
                            let v = self.prepare_call_arg(*cur, arg.value, param);
                            values.push((arg.parameter == VALUE, method, v));
                        }
                        p => options[p] = Some(self.val(arg.value)),
                    }
                }
                let sink_ptr = destination.unwrap_or_else(|| {
                    let sty = layout_of(self.module.program, sink_ty).ty;
                    if sty.has_abi_slot() {
                        let slot = self.func.alloca(&sty);
                        self.func.store(*cur, &LlvmVal::zero(sty), &slot);
                        slot
                    } else {
                        LlvmVal::null_ptr()
                    }
                });
                let [sep, end] = options.map(Option::unwrap);
                let w_ret_ty = layout_of(
                    self.module.program,
                    &self.module.program.functions[write_fn.0].call_type(),
                )
                .ty;
                let result_slot = self.func.alloca(&w_ret_ty);
                let done_bb = self.func.add_fresh_block("pr_done");
                let done_label = self.func.blocks[done_bb].label.clone();

                for (i, (starts_val, method, val)) in values.into_iter().enumerate() {
                    if i != 0 && starts_val {
                        let out = self.func.call(
                            *cur,
                            &self.module.symbol(write_fn.0),
                            &[sink_ptr.clone(), sep.clone()],
                            w_ret_ty.clone(),
                        );
                        self.func.store(*cur, &out, &result_slot);
                        let tag = self.func.extractvalue(*cur, &out, 0, LlvmType::I32);
                        let ok = self.func.icmp(*cur, "eq", &tag, &LlvmVal::int(32, 0));
                        let next_bb = self.func.add_fresh_block("pr_n");
                        let next_label = self.func.blocks[next_bb].label.clone();
                        self.func.cond_br(*cur, &ok, &next_label, &done_label);
                        *cur = next_bb;
                    }
                    let out = self.func.call(
                        *cur,
                        &self.module.symbol(method.0),
                        &[val, sink_ptr.clone()],
                        w_ret_ty.clone(),
                    );
                    self.func.store(*cur, &out, &result_slot);
                    let tag = self.func.extractvalue(*cur, &out, 0, LlvmType::I32);
                    let ok = self.func.icmp(*cur, "eq", &tag, &LlvmVal::int(32, 0));
                    let next_bb = self.func.add_fresh_block("pr_n");
                    let next_label = self.func.blocks[next_bb].label.clone();
                    self.func.cond_br(*cur, &ok, &next_label, &done_label);
                    *cur = next_bb;
                }
                let final_out = self.func.call(
                    *cur,
                    &self.module.symbol(write_fn.0),
                    &[sink_ptr, end],
                    w_ret_ty.clone(),
                );
                self.func.store(*cur, &final_out, &result_slot);
                self.func.br(*cur, &done_label);
                *cur = done_bb;
                Ok(Some(self.func.load(*cur, &result_slot, w_ret_ty)))
            }
            _ => unreachable!("specialized print"),
        }
    }
}
