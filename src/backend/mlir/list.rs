use super::{Function, Span, Type, UNIT, Value, VariantId, layout};
use crate::checked::{CheckedArgument, CheckedExpr, ListOp};

const PTR: &str = "!llvm.ptr";

impl<'p> Function<'_, 'p> {
    pub(super) fn list_operation(
        &mut self,
        op: ListOp,
        args: &'p [CheckedArgument],
        ty: &Type,
        span: Span,
    ) -> Option<Value> {
        use ListOp::*;
        if op == New {
            return Some(self.zero(layout::LIST));
        }
        if op == From {
            return self.list_from(&args[0].value, span);
        }
        let receiver = self.address(&args[0].value)?;
        let elem = args[0].value.ty.element().unwrap();
        let elem_ir = self.ty(elem);
        let list = self.load(&receiver, layout::LIST);
        let (base, len) = self.view_parts(&list);
        let len_ptr = self.gep(&receiver, layout::LIST, "0, 1", "");
        let zero = self.int("i64", 0);
        let one = self.int("i64", 1);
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
        let item = self.expr(&args[1].value)?;
        let full_cap = self.extract(&list, 2, "i64");
        let full = self.icmp("eq", &len, &full_cap);
        let target = self.choose(
            &full,
            PTR,
            |this| Some(this.grow_list(&receiver, &list, elem)),
            |_| Some(base),
        )?;
        let null = self.zero(PTR);
        let accepted = self.icmp("ne", &target, &null);
        let insert = |this: &mut Self| {
            let slot = this.element_ptr(&target, &elem_ir, &len);
            this.store(&slot, &item);
            let next = this.op("add", &len, &one);
            this.store(&len_ptr, &next);
        };
        if op == Push {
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

    fn list_from(&mut self, source: &'p CheckedExpr, span: Span) -> Option<Value> {
        let view = self.sequence(source)?;
        let (base, len) = self.view_parts(&view);
        let elem = source.ty.element().unwrap();
        let storage = layout::of(self.module.program, elem);
        let zero = self.int("i64", 0);
        let nonempty = self.icmp("ne", &len, &zero);
        self.module.alloc_zeroed = true;
        self.choose(
            &nonempty,
            layout::LIST,
            |this| {
                let max = this.int("i64", i64::MAX as u64 / storage.size.max(1));
                let fits = this.icmp("ule", &len, &max);
                this.require(&fits, span, "List allocation refused");
                let (size, align) = this.list_bytes(&len, elem);
                let data = this.call("__vero_alloc_zeroed", &[size, align], PTR);
                let null = this.zero(PTR);
                let allocated = this.icmp("ne", &data, &null);
                this.require(&allocated, span, "List allocation refused");
                this.counted(&len, |this, index| {
                    let src = this.element_ptr(&base, &storage.ir, &index);
                    let dest = this.element_ptr(&data, &storage.ir, &index);
                    let item = this.load(&src, &storage.ir);
                    this.store(&dest, &item);
                });
                let list = this.zero(layout::LIST);
                let list = this.insert(&list, 0, &data);
                let list = this.insert(&list, 1, &len);
                Some(this.insert(&list, 2, &len))
            },
            |this| Some(this.zero(layout::LIST)),
        )
    }

    pub(super) fn list_view(&mut self, expr: &'p CheckedExpr) -> Option<Value> {
        let address = self.address(expr)?;
        let list = self.load(&address, layout::LIST);
        let (base, len) = self.view_parts(&list);
        Some(self.view(&base, &len))
    }

    fn grow_list(&mut self, receiver: &Value, old: &Value, elem: &Type) -> Value {
        self.module.alloc_zeroed = true;
        let layout = layout::of(self.module.program, elem);
        let old_cap = self.extract(old, 2, "i64");
        let (base, len) = self.view_parts(old);
        let zero = self.int("i64", 0);
        let initial = self.int("i64", 4);
        let empty = self.icmp("eq", &old_cap, &zero);
        // Old capacity is at most i64::MAX, so doubling fits unsigned i64.
        let doubled = self.op("add", &old_cap, &old_cap);
        let cap = self.select(&empty, &initial, &doubled);
        let max = self.int("i64", i64::MAX as u64 / layout.size.max(1));
        let fits = self.icmp("ule", &cap, &max);
        let null = self.zero(PTR);
        self.choose(
            &fits,
            PTR,
            |this| {
                let (size, align) = this.list_bytes(&cap, elem);
                let data = this.call("__vero_alloc_zeroed", &[size, align], PTR);
                let allocated = this.icmp("ne", &data, &null);
                this.choose(
                    &allocated,
                    PTR,
                    |this| {
                        // Move the initialized prefix; neither the old buffer nor its
                        // stale bytes retain element ownership after this transfer.
                        this.counted(&len, |this, index| {
                            let from = this.element_ptr(&base, &layout.ir, &index);
                            let to = this.element_ptr(&data, &layout.ir, &index);
                            let value = this.load(&from, &layout.ir);
                            this.store(&to, &value);
                        });
                        this.free_list(old, elem);
                        let data_ptr = this.gep(receiver, layout::LIST, "0, 0", "");
                        let cap_ptr = this.gep(receiver, layout::LIST, "0, 2", "");
                        this.store(&data_ptr, &data);
                        this.store(&cap_ptr, &cap);
                        Some(data)
                    },
                    |_| Some(null.clone()),
                )
            },
            |_| Some(null.clone()),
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

    pub(super) fn drop_list(&mut self, ptr: &Value, elem: &Type) {
        let list = self.load(ptr, layout::LIST);
        if self.module.drop_id(elem).is_some() {
            let (base, len) = self.view_parts(&list);
            let one = self.int("i64", 1);
            let last = self.op("sub", &len, &one);
            self.counted(&len, |this, offset| {
                let index = this.op("sub", &last, &offset);
                let slot = this.element_ptr(&base, &this.ty(elem), &index);
                this.drop_ptr(&slot, elem);
            });
        }
        self.free_list(&list, elem);
    }
}
