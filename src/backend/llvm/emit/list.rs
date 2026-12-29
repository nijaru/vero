use super::buffer::{Buffer, int};
use super::*;
use crate::checked::{DequeOp, ListOp};

impl FnEmitter<'_, '_> {
    fn new_list(
        &mut self,
        cur: &mut usize,
        op: ListOp,
        args: &[crate::mir::CallArg],
        ret: &Type,
        span: Span,
    ) -> LlvmVal {
        let Type::Result { ok, .. } = ret else {
            unreachable!()
        };
        let elem = layout_of(self.module.program, ok.element().unwrap());
        let (source, n) = if op == ListOp::From {
            let (p, n) = self.sequence_parts(*cur, args[0].value);
            (Some(p), n)
        } else {
            let n = self.operand(*cur, args[0].value);
            let valid = self.func.icmp(*cur, "sge", &n, &int(0));
            self.emit_require(cur, &valid, span, "negative List size");
            (None, n)
        };
        let ptr = self.allocate(cur, &n, &elem);
        let empty = self.func.icmp(*cur, "eq", &n, &int(0));
        let alloc = self.func.icmp(*cur, "ne", &ptr, &LlvmVal::null_ptr());
        let accepted = self.func.binop(*cur, "or", &empty, &alloc);
        let no = self.refused(*cur, ret, None);
        self.when(cur, &accepted, no, |this, bb| {
            if let Some(src) = source {
                this.copy_items(*bb, &ptr, &src, &n, elem.size);
            } else if op == ListOp::Filled {
                let fill = this.operand(*bb, args[1].value);
                this.func.counted(bb, &n, |f, bb, i, _| {
                    let slot = f.gep_elem(*bb, &elem.ty, &ptr, i);
                    f.store(*bb, &fill, &slot);
                });
            }
            let mut list = LlvmVal::zero(layout_of(this.module.program, ok).ty);
            list = this.func.insertvalue(*bb, &list, &ptr, 0);
            if op != ListOp::WithCapacity {
                list = this.func.insertvalue(*bb, &list, &n, 1);
            }
            list = this.func.insertvalue(*bb, &list, &n, 2);
            this.emit_sum(*bb, ret, VariantId::Ok, &[list])
        })
    }
    pub(super) fn list_op(
        &mut self,
        cur: &mut usize,
        op: ListOp,
        args: &[crate::mir::CallArg],
        ret: &Type,
        span: Span,
    ) -> Result<Option<LlvmVal>> {
        use ListOp::*;
        let id = args[0].value;
        let construct = matches!(op, WithCapacity | From | Filled);
        let owner_ty = if construct {
            let Type::Result { ok, .. } = ret else {
                unreachable!()
            };
            *ok.clone()
        } else {
            self.argument_ty(id).clone()
        };
        if construct && matches!(owner_ty, Type::List(_)) {
            return Ok(Some(self.new_list(cur, op, args, ret, span)));
        }
        let elem = match &owner_ty {
            Type::Table(..) => return self.table_capacity(cur, op, &owner_ty, args, ret, span),
            Type::Map { .. } | Type::Struct(..) | Type::Pool(..) => {
                return self.collection_capacity(cur, op, &owner_ty, args, ret, span);
            }
            Type::List(t) | Type::Deque(t) => t,
            _ => {
                return Err(Diagnostic::invalid(
                    "V0900",
                    format!("unsupported capacity operation for {owner_ty:?}"),
                ));
            }
        };
        let value = if construct {
            LlvmVal::zero(layout_of(self.module.program, &owner_ty).ty)
        } else {
            self.operand(*cur, id)
        };
        let owner = if construct {
            self.spill(*cur, &value)
        } else {
            self.val(id)
        };
        let old = Buffer::new(
            &mut self.func,
            *cur,
            &value,
            layout_of(self.module.program, elem),
        );
        if op == Reserve && args.len() == 1 {
            return Ok(Some(old.cap));
        }
        let len_ptr = self.func.gep_struct_field(*cur, &old.ty, &owner, 1);
        let len = &old.len;
        if matches!(op, Clear | Truncate) {
            let keep = if op == Clear {
                int(0)
            } else {
                let n = self.operand(*cur, args[1].value);
                let valid = self.func.icmp(*cur, "sge", &n, &int(0));
                self.emit_require(cur, &valid, span, "negative List truncation length");
                let shorter = self.func.icmp(*cur, "ult", &n, len);
                self.func.select(*cur, &shorter, &n, len)
            };
            self.func.store(*cur, &keep, &len_ptr);
            if let Some(glue) = self.module.glue(elem)? {
                old.drop_suffix(&mut self.func, cur, &keep, &glue);
            }
            return Ok(None);
        }
        if op == Pop {
            let has = self.func.icmp(*cur, "ne", len, &int(0));
            let no = self.emit_sum(*cur, ret, VariantId::None, &[]);
            return Ok(Some(self.when(cur, &has, no, |this, bb| {
                let last = this.func.binop(*bb, "sub", len, &int(1));
                let slot = old.slot(&mut this.func, *bb, &last);
                let item = this.func.load(*bb, &slot, old.elem.ty.clone());
                this.func.store(*bb, &last, &len_ptr);
                this.emit_sum(*bb, ret, VariantId::Some, &[item])
            })));
        }
        if op == SwapRemove {
            let idx = self.operand(*cur, args[1].value);
            let valid = self.func.icmp(*cur, "ult", &idx, len);
            self.emit_require(cur, &valid, span, "List removal index out of bounds");
            let last = self.func.binop(*cur, "sub", len, &int(1));
            let slot = old.slot(&mut self.func, *cur, &idx);
            let removed = self.func.load(*cur, &slot, old.elem.ty.clone());
            let end = old.slot(&mut self.func, *cur, &last);
            let replacement = self.func.load(*cur, &end, old.elem.ty.clone());
            self.func.store(*cur, &replacement, &slot);
            self.func.store(*cur, &last, &len_ptr);
            return Ok(Some(removed));
        }
        let mut source = None;
        let item = (op == PushRecover).then(|| self.operand(*cur, args[1].value));
        let required = match op {
            Append | Extend | ExtendReserved => {
                let (from, n) = self.sequence_parts(*cur, args[1].value);
                let required = self.func.binop(*cur, "add", len, &n);
                source = Some((from, n));
                required
            }
            Reserve | Resize | WithCapacity => {
                let n = self.operand(*cur, args[usize::from(!construct)].value);
                let valid = self.func.icmp(*cur, "sge", &n, &int(0));
                self.emit_require(
                    cur,
                    &valid,
                    span,
                    if old.head.is_some() {
                        "negative collection capacity"
                    } else {
                        "negative List size"
                    },
                );
                if op == Reserve {
                    self.func.binop(*cur, "add", len, &n)
                } else {
                    n
                }
            }
            PushRecover => self.func.binop(*cur, "add", len, &int(1)),
            _ => unreachable!(),
        };
        let accepted = if op == ExtendReserved {
            let fits = self.func.icmp(*cur, "ule", &required, &old.cap);
            self.emit_require(cur, &fits, span, "List extension exceeds capacity");
            LlvmVal::bool(true)
        } else {
            self.ensure_buffer(cur, &owner, &old, &required)
        };
        let unit = op == ExtendReserved;
        let no = if unit {
            LlvmVal::zero(LlvmType::Void)
        } else {
            self.refused(*cur, ret, item.as_ref())
        };
        let result = self.when(cur, &accepted, no, |this, bb| {
            if construct {
                let v = this.func.load(*bb, &owner, old.ty.clone());
                return this.emit_sum(*bb, ret, VariantId::Ok, &[v]);
            }
            if op != Reserve {
                let ptr = this.func.load(*bb, &owner, LlvmType::Ptr);
                let dst = this.func.gep_elem(*bb, &old.elem.ty, &ptr, len);
                if let Some(item) = item {
                    this.func.store(*bb, &item, &dst);
                }
                if let Some((src, n)) = source {
                    this.copy_items(*bb, &dst, &src, &n, old.elem.size);
                    if op == Append {
                        let other = this.val(args[1].value);
                        this.func.set_field(*bb, &other, &old.ty, 1, &int(0));
                    }
                }
                if op == Resize {
                    let fill = this.operand(*bb, args[2].value);
                    let grows = this.func.icmp(*bb, "ugt", &required, len);
                    let delta = this.func.binop(*bb, "sub", &required, len);
                    let count = this.func.select(*bb, &grows, &delta, &int(0));
                    this.func.counted(bb, &count, |f, bb, i, _| {
                        let p = f.gep_elem(*bb, &old.elem.ty, &dst, i);
                        f.store(*bb, &fill, &p);
                    });
                }
                this.func.store(*bb, &required, &len_ptr);
            }
            if unit {
                LlvmVal::zero(LlvmType::Void)
            } else {
                this.emit_sum(*bb, ret, VariantId::Ok, &[])
            }
        });
        Ok((!unit).then_some(result))
    }

    pub(super) fn deque_op(
        &mut self,
        cur: &mut usize,
        op: DequeOp,
        args: &[crate::mir::CallArg],
        ret: &Type,
    ) -> Result<Option<LlvmVal>> {
        use DequeOp::*;
        let id = args[0].value;
        let Type::Deque(elem) = self.argument_ty(id).clone() else {
            unreachable!()
        };
        let value = self.operand(*cur, id);
        let owner = self.val(id);
        let old = Buffer::new(
            &mut self.func,
            *cur,
            &value,
            layout_of(self.module.program, &elem),
        );
        match op {
            Clear => {
                if let Some(glue) = self.module.glue(&elem)? {
                    old.drop_suffix(&mut self.func, cur, &int(0), &glue);
                }
                for i in [1, 3] {
                    self.func.set_field(*cur, &owner, &old.ty, i, &int(0));
                }
                Ok(None)
            }
            PushFrontRecover | PushBackRecover => {
                let item = self.operand(*cur, args[1].value);
                let n = self.func.binop(*cur, "add", &old.len, &int(1));
                let ok = self.ensure_buffer(cur, &owner, &old, &n);
                let no = self.refused(*cur, ret, Some(&item));
                Ok(Some(self.when(cur, &ok, no, |this, bb| {
                    let new = this.func.load(*bb, &owner, old.ty.clone());
                    let ring = Buffer::new(&mut this.func, *bb, &new, old.elem);
                    let index = if op == PushFrontRecover {
                        let head = ring.index(&mut this.func, *bb, &int(-1));
                        this.func.set_field(*bb, &owner, &ring.ty, 3, &head);
                        head
                    } else {
                        ring.index(&mut this.func, *bb, &ring.len)
                    };
                    let slot = this.func.gep_elem(*bb, &ring.elem.ty, &ring.base, &index);
                    this.func.store(*bb, &item, &slot);
                    this.func.set_field(*bb, &owner, &ring.ty, 1, &n);
                    this.emit_sum(*bb, ret, VariantId::Ok, &[])
                })))
            }
            _ => {
                let inspect = matches!(op, InspectFront | InspectBack);
                let has = self.func.icmp(*cur, "ne", &old.len, &int(0));
                let no = if inspect {
                    LlvmVal::null_ptr()
                } else {
                    self.emit_sum(*cur, ret, VariantId::None, &[])
                };
                Ok(Some(self.when(cur, &has, no, |this, bb| {
                    let last = this.func.binop(*bb, "sub", &old.len, &int(1));
                    let first = matches!(op, Front | PopFront | InspectFront);
                    let index = if first { int(0) } else { last.clone() };
                    let slot = old.slot(&mut this.func, *bb, &index);
                    if inspect {
                        return slot;
                    }
                    let item = this.func.load(*bb, &slot, old.elem.ty.clone());
                    if matches!(op, PopFront | PopBack) {
                        this.func.set_field(*bb, &owner, &old.ty, 1, &last);
                        if first {
                            let next = old.index(&mut this.func, *bb, &int(1));
                            this.func.set_field(*bb, &owner, &old.ty, 3, &next);
                        }
                    }
                    this.emit_sum(*bb, ret, VariantId::Some, &[item])
                })))
            }
        }
    }
}
