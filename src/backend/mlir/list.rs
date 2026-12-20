use super::{Function, Span, Type, UNIT, Value, VariantId, layout};
use crate::checked::{CheckedArgument, CheckedExpr, ListOp};

const PTR: &str = "!llvm.ptr";

enum ListInit {
    Copy(Value),
    Fill(Value),
}

impl<'p> Function<'_, 'p> {
    pub(super) fn list_operation(
        &mut self,
        op: ListOp,
        args: &'p [CheckedArgument],
        ty: &Type,
        span: Span,
    ) -> Option<Value> {
        use ListOp::*;
        if matches!(op, From | WithCapacity | Filled) {
            let list_ty = match ty {
                Type::Result { ok, .. } => ok.as_ref(),
                _ => ty,
            };
            let elem = list_ty.element().unwrap();
            if op == From {
                let view = self.sequence(&args[0].value)?;
                let (base, len) = self.view_parts(&view);
                return self.new_list(&len, elem, ty, span, Some(ListInit::Copy(base)));
            }
            let n = self.expr(&args[0].value)?;
            let init = if op == Filled {
                Some(ListInit::Fill(self.expr(&args[1].value)?))
            } else {
                None
            };
            self.check_list_size(&n, span);
            return self.new_list(&n, elem, ty, span, init);
        }
        let receiver = self.address(&args[0].value)?;
        let owner = &args[0].value.ty;
        if op == Clear && !matches!(owner, Type::List(_)) {
            match owner {
                Type::Table(_, row) => self.clear_table(&receiver, owner, row),
                Type::Pool(_, item) => self.clear_pool(&receiver, item),
                Type::Map { .. } => self.clear_map(&receiver, owner),
                Type::Struct(..) => {
                    self.clear_map(&receiver, layout::field(self.module.program, owner, 0))
                }
                _ => unreachable!("checked collection clear"),
            }
            return Some(self.unit());
        }
        let elem = owner.element().unwrap();
        let elem_ir = self.ty(elem);
        let list = self.load(&receiver, layout::LIST);
        let (base, len) = self.view_parts(&list);
        let len_ptr = self.gep(&receiver, layout::LIST, "0, 1", "");
        let zero = self.int("i64", 0);
        let one = self.int("i64", 1);
        if matches!(op, Reserve | Resize) {
            let n = self.expr(&args[1].value)?;
            let fill = if op == Resize {
                Some(self.expr(&args[2].value)?)
            } else {
                None
            };
            self.check_list_size(&n, span);
            // Both operands are nonnegative signed integers; the sum fits u64.
            let required = if op == Reserve {
                self.op("add", &len, &n)
            } else {
                n
            };
            let (target, accepted) = self.prepare_list(&receiver, &list, &required, elem)?;
            return self.on_allocation(&accepted, ty, span, "List allocation refused", |this| {
                if let Some(value) = fill {
                    // Copy elements have no destructor. Shrinking only changes len.
                    let grows = this.icmp("ugt", &required, &len);
                    let delta = this.op("sub", &required, &len);
                    let count = this.select(&grows, &delta, &zero);
                    this.counted(&count, |this, i| {
                        let offset = this.op("add", &len, &i);
                        let slot = this.element_ptr(&target, &elem_ir, &offset);
                        this.store(&slot, &value);
                    });
                    this.store(&len_ptr, &required);
                }
            });
        }
        if op == Pop {
            let nonempty = self.icmp("ne", &len, &zero);
            return self.choose(
                &nonempty,
                &self.ty(ty),
                |this| {
                    let last = this.op("sub", &len, &one);
                    let slot = this.element_ptr(&base, &elem_ir, &last);
                    let item = this.load(&slot, &elem_ir);
                    this.store(&len_ptr, &last);
                    Some(this.sum(ty, VariantId::Some, &[(0, item)]))
                },
                |this| Some(this.sum(ty, VariantId::None, &[])),
            );
        }
        if matches!(op, Clear | Truncate) {
            let end = if op == Truncate {
                let end = self.expr(&args[1].value)?;
                let valid = self.icmp("sge", &end, &zero);
                self.require(&valid, span, "negative List truncation length");
                let shorter = self.icmp("ult", &end, &len);
                self.select(&shorter, &end, &len)
            } else {
                zero
            };
            self.store(&len_ptr, &end);
            self.drop_list_suffix(&base, &len, &end, elem);
            return Some(self.unit());
        }
        if op == SwapRemove {
            let index = self.expr(&args[1].value)?;
            let valid = self.icmp("ult", &index, &len);
            self.require(&valid, span, "List removal index out of bounds");
            let last = self.op("sub", &len, &one);
            let slot = self.element_ptr(&base, &elem_ir, &index);
            let removed = self.load(&slot, &elem_ir);
            let swap = self.icmp("ne", &last, &index);
            let relocate = self.label();
            let done = self.label();
            self.conditional(&swap, relocate, done);
            self.begin(relocate);
            let last_slot = self.element_ptr(&base, &elem_ir, &last);
            let replacement = self.load(&last_slot, &elem_ir);
            self.store(&slot, &replacement);
            self.jump(done);
            self.begin(done);
            // The final slot is no longer live, including when index == last.
            self.store(&len_ptr, &last);
            return Some(removed);
        }
        if matches!(op, Append | Extend | ExtendReserved) {
            // append transfers ownership; extend only reads a disjoint span.
            let (source, moved) = if op == Append {
                let other = self.address(&args[1].value)?;
                (self.load(&other, layout::LIST), Some(other))
            } else {
                (self.sequence(&args[1].value)?, None)
            };
            let (from, count) = self.view_parts(&source);
            // Both lengths are at most int.max, so the sum fits unsigned i64.
            let required = self.op("add", &len, &count);
            let (target, accepted, message) = if op == ExtendReserved {
                let capacity = self.extract(&list, 2, "i64");
                (
                    base,
                    self.icmp("ule", &required, &capacity),
                    "List extension exceeds capacity",
                )
            } else {
                let (target, accepted) = self.prepare_list(&receiver, &list, &required, elem)?;
                (target, accepted, "List allocation refused")
            };
            return self.on_allocation(&accepted, ty, span, message, |this| {
                let dest = this.element_ptr(&target, &elem_ir, &len);
                let stride = layout::of(this.module.program, elem).size;
                this.copy_elements(&dest, &from, &count, stride);
                if let Some(other) = moved {
                    let other_len = this.gep(&other, layout::LIST, "0, 1", "");
                    this.store(&other_len, &zero);
                }
                this.store(&len_ptr, &required);
            });
        }
        let item = self.expr(&args[1].value)?;
        let full_cap = self.extract(&list, 2, "i64");
        let required = self.op("add", &len, &one);
        let full = self.icmp("eq", &len, &full_cap);
        let target = self.choose(
            &full,
            PTR,
            |this| Some(this.grow_list(&receiver, &list, &required, elem)),
            |_| Some(base),
        )?;
        let null = self.zero(PTR);
        let accepted = self.icmp("ne", &target, &null);
        let insert = |this: &mut Self| {
            let slot = this.element_ptr(&target, &elem_ir, &len);
            this.store(&slot, &item);
            this.store(&len_ptr, &required);
        };
        if op == PushLiteral {
            self.require(&accepted, span, "List allocation refused");
            insert(self);
            return Some(self.unit());
        }
        self.choose(
            &accepted,
            &self.ty(ty),
            |this| {
                insert(this);
                Some(this.sum(ty, VariantId::Ok, &[]))
            },
            |this| Some(this.unaccepted_item(ty, &item)),
        )
    }

    fn check_list_size(&mut self, n: &Value, span: Span) {
        let zero = self.int("i64", 0);
        let valid = self.icmp("sge", n, &zero);
        self.require(&valid, span, "negative List size");
    }

    fn new_list(
        &mut self,
        n: &Value,
        elem: &Type,
        ty: &Type,
        span: Span,
        init: Option<ListInit>,
    ) -> Option<Value> {
        let data = self.allocate_list_data(n, elem);
        let zero = self.int("i64", 0);
        let empty = self.icmp("eq", n, &zero);
        let null = self.zero(PTR);
        let allocated = self.icmp("ne", &data, &null);
        let accepted = self.op("or", &empty, &allocated);
        let build = |this: &mut Self| {
            let mut list = this.zero(layout::LIST);
            list = this.insert(&list, 0, &data);
            if let Some(init) = init {
                let storage = layout::of(this.module.program, elem);
                match init {
                    ListInit::Copy(base) => this.copy_elements(&data, &base, n, storage.size),
                    ListInit::Fill(value) => this.counted(n, |this, i| {
                        let dest = this.element_ptr(&data, &storage.ir, &i);
                        this.store(&dest, &value);
                    }),
                }
                list = this.insert(&list, 1, n);
            }
            this.insert(&list, 2, n)
        };
        let Type::Result { err, .. } = ty else {
            self.require(&accepted, span, "List allocation refused");
            return Some(build(self));
        };
        self.choose(
            &accepted,
            &self.ty(ty),
            |this| {
                let list = build(this);
                Some(this.sum(ty, VariantId::Ok, &[(0, list)]))
            },
            |this| {
                let refused = layout::variants(this.module.program, err)[0];
                let error = this.sum(err, refused, &[]);
                Some(this.sum(ty, VariantId::Err, &[(0, error)]))
            },
        )
    }

    fn prepare_list(
        &mut self,
        receiver: &Value,
        list: &Value,
        required: &Value,
        elem: &Type,
    ) -> Option<(Value, Value)> {
        let capacity = self.extract(list, 2, "i64");
        let grows = self.icmp("ugt", required, &capacity);
        let data = self.choose(
            &grows,
            PTR,
            |this| Some(this.grow_list(receiver, list, required, elem)),
            |this| Some(this.extract(list, 0, PTR)),
        )?;
        // Reusing an empty allocation is success even though its base is null.
        let null = self.zero(PTR);
        let allocated = self.icmp("ne", &data, &null);
        let reused = self.invert(&grows);
        Some((data, self.op("or", &reused, &allocated)))
    }

    fn allocate_list_data(&mut self, cap: &Value, elem: &Type) -> Value {
        self.module.alloc = true;
        let stride = layout::of(self.module.program, elem).size.max(1);
        let max = self.int("i64", i64::MAX as u64 / stride);
        let fits = self.icmp("ule", cap, &max);
        let zero = self.int("i64", 0);
        let nonempty = self.icmp("ne", cap, &zero);
        let allocate = self.op("and", &fits, &nonempty);
        self.choose(
            &allocate,
            PTR,
            |this| {
                let (size, align) = this.list_bytes(cap, elem);
                Some(this.call("__vero_alloc", &[size, align], PTR))
            },
            |this| Some(this.zero(PTR)),
        )
        .unwrap()
    }

    pub(super) fn list_view(&mut self, expr: &'p CheckedExpr) -> Option<Value> {
        let address = self.address(expr)?;
        let list = self.load(&address, layout::LIST);
        let (base, len) = self.view_parts(&list);
        Some(self.view(&base, &len))
    }

    fn grow_list(&mut self, receiver: &Value, old: &Value, required: &Value, elem: &Type) -> Value {
        let layout = layout::of(self.module.program, elem);
        let old_cap = self.extract(old, 2, "i64");
        let (base, len) = self.view_parts(old);
        let zero = self.int("i64", 0);
        let initial = self.int("i64", 4);
        let empty = self.icmp("eq", &old_cap, &zero);
        // Old capacity is at most i64::MAX, so doubling fits unsigned i64.
        let doubled = self.op("add", &old_cap, &old_cap);
        let preferred = self.select(&empty, &initial, &doubled);
        let max = self.int("i64", i64::MAX as u64 / layout.size.max(1));
        let oversized = self.icmp("ugt", &preferred, &max);
        let too_small = self.icmp("ult", &preferred, required);
        let use_required = self.op("or", &oversized, &too_small);
        let cap = self.select(&use_required, required, &preferred);
        let data = self.allocate_list_data(&cap, elem);
        let null = self.zero(PTR);
        let allocated = self.icmp("ne", &data, &null);
        self.choose(
            &allocated,
            PTR,
            |this| {
                // Move only the initialized prefix. Refusal leaves the owner intact.
                this.copy_elements(&data, &base, &len, layout.size);
                this.free_list(old, elem);
                let data_ptr = this.gep(receiver, layout::LIST, "0, 0", "");
                let cap_ptr = this.gep(receiver, layout::LIST, "0, 2", "");
                this.store(&data_ptr, &data);
                this.store(&cap_ptr, &cap);
                Some(data)
            },
            |_| Some(null),
        )
        .unwrap()
    }

    pub(super) fn list_bytes(&mut self, cap: &Value, elem: &Type) -> (Value, Value) {
        let storage = layout::of(self.module.program, elem);
        let stride = self.int("i64", storage.size.max(1));
        (self.op("mul", cap, &stride), self.int("i64", storage.align))
    }

    pub(super) fn free_list(&mut self, list: &Value, elem: &Type) {
        let base = self.extract(list, 0, PTR);
        let cap = self.extract(list, 2, "i64");
        let (size, align) = self.list_bytes(&cap, elem);
        self.call("__vero_dealloc", &[base, size, align], UNIT);
    }

    fn drop_list_suffix(&mut self, base: &Value, len: &Value, keep: &Value, elem: &Type) {
        if self.module.drop_id(elem).is_some() {
            let one = self.int("i64", 1);
            let last = self.op("sub", len, &one);
            let count = self.op("sub", len, keep);
            self.counted(&count, |this, offset| {
                let index = this.op("sub", &last, &offset);
                let slot = this.element_ptr(base, &this.ty(elem), &index);
                this.drop_ptr(&slot, elem);
            });
        }
    }

    pub(super) fn drop_list(&mut self, ptr: &Value, elem: &Type) {
        let list = self.load(ptr, layout::LIST);
        let (base, len) = self.view_parts(&list);
        let zero = self.int("i64", 0);
        self.drop_list_suffix(&base, &len, &zero, elem);
        self.free_list(&list, elem);
    }
}
