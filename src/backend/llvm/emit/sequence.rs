use super::*;

impl FnEmitter<'_, '_> {
    pub(super) fn argument_ty(&self, id: ValueId) -> &Type {
        match &self.body.values[id].ty {
            MirTy::Value(t) | MirTy::PlaceRef(t) => t,
            _ => unreachable!(),
        }
    }
    pub(super) fn view(&mut self, bb: usize, ptr: &LlvmVal, len: &LlvmVal) -> LlvmVal {
        let zero = LlvmVal::zero(LlvmType::Struct(vec![LlvmType::Ptr, LlvmType::I64]));
        let v = self.func.insertvalue(bb, &zero, ptr, 0);
        self.func.insertvalue(bb, &v, len, 1)
    }
    pub(super) fn sequence_parts(&mut self, bb: usize, id: ValueId) -> (LlvmVal, LlvmVal) {
        if let Type::Array { len, .. } = self.argument_ty(id) {
            let count = LlvmVal::int(64, len.array_length().into());
            let ptr = if let Some((ptr, _)) = self.acquired.get(&id) {
                ptr.clone()
            } else {
                self.prepare_arg(bb, id, true)
            };
            return (ptr, count);
        }
        let v = self.operand(bb, id);
        (
            self.func.extractvalue(bb, &v, 0, LlvmType::Ptr),
            self.func.extractvalue(bb, &v, 1, LlvmType::I64),
        )
    }
    /// Keep potentially invalid addresses and loads inside the active branch.
    pub(super) fn when(
        &mut self,
        cur: &mut usize,
        cond: &LlvmVal,
        no: LlvmVal,
        yes: impl FnOnce(&mut Self, &mut usize) -> LlvmVal,
    ) -> LlvmVal {
        let mut active = self.func.add_fresh_block("active");
        let join = self.func.add_fresh_block("join");
        let join_label = self.func.blocks[join].label.clone();
        let active_label = self.func.blocks[active].label.clone();
        self.func.cond_br(*cur, cond, &active_label, &join_label);
        let value = yes(self, &mut active);
        self.func.br(active, &join_label);
        let incoming = vec![
            (no.repr, self.func.blocks[*cur].label.clone()),
            (value.repr, self.func.blocks[active].label.clone()),
        ];
        *cur = join;
        if !no.ty.has_abi_slot() {
            return LlvmVal::zero(no.ty);
        }
        let name = self.func.fresh("selected");
        self.func.blocks[join].phis.push(LlvmPhi {
            result: name.clone(),
            ty: no.ty.clone(),
            incoming,
        });
        LlvmVal::local(no.ty, name)
    }
    pub(super) fn sequence_op(
        &mut self,
        cur: &mut usize,
        op: &BuiltinOp,
        args: &[crate::mir::CallArg],
        ret: &Type,
        span: Span,
    ) -> LlvmVal {
        let receiver = args[0].value;
        let (ptr, len) = self.sequence_parts(*cur, receiver);
        if args.len() == 1 {
            return self.view(*cur, &ptr, &len);
        }
        let ty = self.argument_ty(receiver).clone();
        let elem = layout_of(self.module.program, ty.element().unwrap_or(&Type::U8));
        let arg = self.operand(*cur, args[1].value);
        match op {
            BuiltinOp::SplitAt => {
                let valid = self.func.icmp(*cur, "ule", &arg, &len);
                self.emit_require(cur, &valid, span, "split index out of bounds");
                let left = self.view(*cur, &ptr, &arg);
                let rest = self.func.gep_elem(*cur, &elem.ty, &ptr, &arg);
                let count = self.func.binop(*cur, "sub", &len, &arg);
                let right = self.view(*cur, &rest, &count);
                let pair = LlvmVal::zero(layout_of(self.module.program, ret).ty);
                let pair = self.func.insertvalue(*cur, &pair, &left, 0);
                self.func.insertvalue(*cur, &pair, &right, 1)
            }
            BuiltinOp::Get | BuiltinOp::SpanInspect => {
                let valid = self.func.icmp(*cur, "ult", &arg, &len);
                let inspect = matches!(op, BuiltinOp::SpanInspect);
                let no = if inspect {
                    LlvmVal::null_ptr()
                } else {
                    self.emit_sum(*cur, ret, VariantId::None, &[])
                };
                self.when(cur, &valid, no, |this, bb| {
                    let slot = if elem.size == 0 {
                        this.func.alloca(&elem.ty)
                    } else {
                        this.func.gep_elem(*bb, &elem.ty, &ptr, &arg)
                    };
                    if inspect {
                        slot
                    } else {
                        let item = this.func.load(*bb, &slot, elem.ty);
                        this.emit_sum(*bb, ret, VariantId::Some, &[item])
                    }
                })
            }
            BuiltinOp::Slice { fallible } => {
                let start = self.func.extractvalue(*cur, &arg, 0, LlvmType::I64);
                let stop = self.func.extractvalue(*cur, &arg, 1, LlvmType::I64);
                let inc = self.func.extractvalue(*cur, &arg, 2, LlvmType::I1);
                let open = self.func.extractvalue(*cur, &arg, 3, LlvmType::I1);
                let stop = self.func.select(*cur, &open, &len, &stop);
                let ordered = self.func.icmp(*cur, "ule", &start, &stop);
                let lt = self.func.icmp(*cur, "ult", &stop, &len);
                let le = self.func.icmp(*cur, "ule", &stop, &len);
                let upper = self.func.select(*cur, &inc, &lt, &le);
                let mut valid = self.func.binop(*cur, "and", &ordered, &upper);
                let extra = self.func.cast(*cur, "zext", &inc, LlvmType::I64);
                let end = self.func.binop(*cur, "add", &stop, &extra);
                if ty == Type::Str {
                    self.module.llvm.declare(
                        "__vero_str_boundary",
                        LlvmType::I32,
                        vec![LlvmType::Ptr, LlvmType::I64, LlvmType::I64],
                        "",
                    );
                    valid = self.when(cur, &valid, LlvmVal::bool(false), |this, bb| {
                        let [a, b] = [&start, &end].map(|v| {
                            this.func.call(
                                *bb,
                                "@__vero_str_boundary",
                                &[ptr.clone(), len.clone(), v.clone()],
                                LlvmType::I32,
                            )
                        });
                        let both = this.func.binop(*bb, "and", &a, &b);
                        this.func.cast(*bb, "trunc", &both, LlvmType::I1)
                    });
                }
                let slice = |this: &mut Self, bb: usize| {
                    let first = this.func.gep_elem(bb, &elem.ty, &ptr, &start);
                    let count = this.func.binop(bb, "sub", &end, &start);
                    this.view(bb, &first, &count)
                };
                if !fallible {
                    self.emit_require(cur, &valid, span, "slice bounds out of range");
                    return slice(self, *cur);
                }
                let empty = self.view(*cur, &LlvmVal::null_ptr(), &LlvmVal::int(64, 0));
                let v = self.when(cur, &valid, empty, |this, bb| slice(this, *bb));
                self.checked_result(*cur, ret, &valid, v)
            }
            BuiltinOp::ReadEndian { width, little } => {
                let last = self
                    .func
                    .binop(*cur, "sub", &len, &LlvmVal::int(64, (*width).into()));
                let within = self.func.icmp(*cur, "sle", &arg, &last);
                let positive = self.func.icmp(*cur, "sge", &arg, &LlvmVal::int(64, 0));
                let valid = self.func.binop(*cur, "and", &within, &positive);
                let bits = u32::from(*width) * 8;
                let value = self.when(cur, &valid, LlvmVal::int(bits, 0), |this, bb| {
                    let mut result = LlvmVal::int(bits, 0);
                    for i in 0..*width {
                        let idx = this
                            .func
                            .binop(*bb, "add", &arg, &LlvmVal::int(64, i.into()));
                        let slot = this.func.gep_elem(*bb, &LlvmType::I8, &ptr, &idx);
                        let byte = this.func.load(*bb, &slot, LlvmType::I8);
                        if bits == 8 {
                            return byte;
                        }
                        let v = this.func.cast(*bb, "zext", &byte, LlvmType::Int(bits));
                        let shift = if *little { i } else { width - i - 1 };
                        let v = this.func.binop(
                            *bb,
                            "shl",
                            &v,
                            &LlvmVal::int(bits, i128::from(shift) * 8),
                        );
                        result = this.func.binop(*bb, "or", &result, &v);
                    }
                    result
                });
                let Type::Result { ok, .. } = ret else {
                    unreachable!()
                };
                let value = if matches!(**ok, Type::F32 | Type::F64) {
                    self.func.cast(
                        *cur,
                        "bitcast",
                        &value,
                        layout_of(self.module.program, ok).ty,
                    )
                } else {
                    value
                };
                self.checked_result(*cur, ret, &valid, value)
            }
            _ => unreachable!(),
        }
    }
}
