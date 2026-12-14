use super::{Function, Span, Type, UNIT, Value, VariantId, layout};
use crate::checked::{CheckedArgument, DequeOp};

const PTR: &str = "!llvm.ptr";
const BASE: usize = 0;
const LEN: usize = 1;
const CAP: usize = 2;
const HEAD: usize = 3;

// Only len logical slots own elements. The allocation capacity is a power of
// two whenever nonzero, and head is always an in-bounds physical index then.
pub(super) struct Ring {
    pub len: Value,
    base: Value,
    cap: Value,
    head: Value,
    mask: Value,
}

impl<'p> Function<'_, 'p> {
    pub(super) fn deque_operation(
        &mut self,
        op: DequeOp,
        args: &'p [CheckedArgument],
        ty: &Type,
        span: Span,
    ) -> Option<Value> {
        use DequeOp::*;
        if op == New {
            return Some(self.zero(layout::DEQUE));
        }
        let receiver = self.address(&args[0].value)?;
        let Type::Deque(elem) = &args[0].value.ty else {
            unreachable!("checked Deque receiver")
        };
        let deque = self.load(&receiver, layout::DEQUE);
        let zero = self.int("i64", 0);
        if matches!(op, Len | IsEmpty) {
            let len = self.extract(&deque, LEN, "i64");
            return Some(if op == Len {
                len
            } else {
                self.icmp("eq", &len, &zero)
            });
        }
        let ring = self.deque_ring(&deque);
        let one = self.int("i64", 1);
        let ir = self.ty(elem);
        match op {
            Clear => {
                self.drop_ring_items(&ring, elem);
                let len = self.deque_field(&receiver, LEN);
                let head = self.deque_field(&receiver, HEAD);
                self.store(&len, &zero);
                self.store(&head, &zero);
                Some(self.unit())
            }
            PopFront | PopBack | Front | Back | InspectFront | InspectBack => {
                let inspect = matches!(op, InspectFront | InspectBack);
                let nonempty = self.icmp("ne", &ring.len, &zero);
                self.choose(
                    &nonempty,
                    &self.ty(ty),
                    |this| {
                        let last = this.op("sub", &ring.len, &one);
                        let first = matches!(op, PopFront | Front | InspectFront);
                        let index = if first { &zero } else { &last };
                        let slot = this.deque_slot(&ring, &ir, index);
                        if inspect {
                            return Some(slot);
                        }
                        let item = this.load(&slot, &ir);
                        if matches!(op, PopFront | PopBack) {
                            let len = this.deque_field(&receiver, LEN);
                            this.store(&len, &last);
                            if first {
                                let next = this.wrapped_index(&ring, &one);
                                let head = this.deque_field(&receiver, HEAD);
                                this.store(&head, &next);
                            }
                        }
                        Some(this.sum(ty, VariantId::Some, &[(0, item)]))
                    },
                    |this| {
                        Some(if inspect {
                            this.zero(PTR)
                        } else {
                            this.sum(ty, VariantId::None, &[])
                        })
                    },
                )
            }
            PushFront | PushBack | TryPushFront | TryPushBack => {
                let item = self.expr(&args[1].value)?;
                let accepted = self.reserve_deque(&receiver, &ring, elem, &one);
                let insert = |this: &mut Self| {
                    // Growth may have replaced the buffer and reset the head.
                    let deque = this.load(&receiver, layout::DEQUE);
                    let new = this.deque_ring(&deque);
                    let index = if matches!(op, PushFront | TryPushFront) {
                        let previous = this.int("i64", u64::MAX);
                        let head = this.wrapped_index(&new, &previous);
                        let head_ptr = this.deque_field(&receiver, HEAD);
                        this.store(&head_ptr, &head);
                        head
                    } else {
                        this.wrapped_index(&new, &new.len)
                    };
                    let slot = this.element_ptr(&new.base, &ir, &index);
                    this.store(&slot, &item);
                    let next = this.op("add", &new.len, &one);
                    let len_ptr = this.deque_field(&receiver, LEN);
                    this.store(&len_ptr, &next);
                };
                if matches!(op, PushFront | PushBack) {
                    self.require(&accepted, span, "Deque allocation refused");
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
            New | Len | IsEmpty => unreachable!(),
        }
    }

    fn deque_field(&mut self, receiver: &Value, field: usize) -> Value {
        self.gep(receiver, layout::DEQUE, &format!("0, {field}"), "")
    }

    pub(super) fn deque_ring(&mut self, value: &Value) -> Ring {
        let cap = self.extract(value, CAP, "i64");
        let one = self.int("i64", 1);
        let mask = self.op("sub", &cap, &one);
        Ring {
            len: self.extract(value, LEN, "i64"),
            base: self.extract(value, BASE, PTR),
            head: self.extract(value, HEAD, "i64"),
            cap,
            mask,
        }
    }

    fn wrapped_index(&mut self, ring: &Ring, logical: &Value) -> Value {
        let physical = self.op("add", &ring.head, logical);
        self.op("and", &physical, &ring.mask)
    }

    pub(super) fn deque_slot(&mut self, ring: &Ring, ir: &str, logical: &Value) -> Value {
        let index = self.wrapped_index(ring, logical);
        self.element_ptr(&ring.base, ir, &index)
    }

    pub(super) fn deque_capacity(
        &mut self,
        receiver: &Value,
        elem: &Type,
        additional: Option<&Value>,
    ) -> Value {
        let deque = self.load(receiver, layout::DEQUE);
        let ring = self.deque_ring(&deque);
        match additional {
            None => ring.cap,
            Some(n) => self.reserve_deque(receiver, &ring, elem, n),
        }
    }

    fn reserve_deque(
        &mut self,
        receiver: &Value,
        ring: &Ring,
        elem: &Type,
        additional: &Value,
    ) -> Value {
        let required = self.op("add", &ring.len, additional);
        let fits = self.icmp("ule", &required, &ring.cap);
        self.choose(
            &fits,
            "i1",
            |this| Some(this.boolean(true)),
            |this| {
                let cap = this.rounded_capacity(&required);
                Some(this.grow_deque(receiver, ring, elem, cap))
            },
        )
        .unwrap()
    }

    fn grow_deque(&mut self, receiver: &Value, ring: &Ring, elem: &Type, cap: Value) -> Value {
        self.module.alloc = true;
        let storage = layout::of(self.module.program, elem);
        let zero = self.int("i64", 0);
        let max = self.int("i64", i64::MAX as u64 / storage.size.max(1));
        let fits = self.icmp("ule", &cap, &max);
        self.choose(
            &fits,
            "i1",
            |this| {
                let (size, align) = this.deque_bytes(&cap, elem);
                let data = this.call("__vero_alloc", &[size, align], PTR);
                let null = this.zero(PTR);
                let allocated = this.icmp("ne", &data, &null);
                this.choose(
                    &allocated,
                    "i1",
                    |this| {
                        // Relocation transfers ownership without running Drop. No
                        // old slot or metadata changes until allocation succeeds.
                        let tail = this.op("sub", &ring.cap, &ring.head);
                        let wraps = this.icmp("ugt", &ring.len, &tail);
                        let first = this.select(&wraps, &tail, &ring.len);
                        let second = this.op("sub", &ring.len, &first);
                        let src = this.element_ptr(&ring.base, &storage.ir, &ring.head);
                        this.copy_elements(&data, &src, &first, storage.size);
                        let dst = this.element_ptr(&data, &storage.ir, &first);
                        this.copy_elements(&dst, &ring.base, &second, storage.size);
                        this.free_deque(ring, elem);
                        for (field, value) in [(BASE, &data), (CAP, &cap), (HEAD, &zero)] {
                            let address = this.deque_field(receiver, field);
                            this.store(&address, value);
                        }
                        Some(this.boolean(true))
                    },
                    |this| Some(this.boolean(false)),
                )
            },
            |this| Some(this.boolean(false)),
        )
        .unwrap()
    }

    fn deque_bytes(&mut self, cap: &Value, elem: &Type) -> (Value, Value) {
        let storage = layout::of(self.module.program, elem);
        let stride = self.int("i64", storage.size.max(1));
        (self.op("mul", cap, &stride), self.int("i64", storage.align))
    }

    pub(super) fn free_deque(&mut self, ring: &Ring, elem: &Type) {
        let (size, align) = self.deque_bytes(&ring.cap, elem);
        self.call("__vero_dealloc", &[ring.base.clone(), size, align], UNIT);
    }

    fn drop_ring_items(&mut self, ring: &Ring, elem: &Type) {
        if self.module.drop_id(elem).is_some() {
            let one = self.int("i64", 1);
            let last = self.op("sub", &ring.len, &one);
            self.counted(&ring.len, |this, offset| {
                let logical = this.op("sub", &last, &offset);
                let slot = this.deque_slot(ring, &this.ty(elem), &logical);
                this.drop_ptr(&slot, elem);
            });
        }
    }

    pub(super) fn drop_deque(&mut self, ptr: &Value, elem: &Type) {
        let deque = self.load(ptr, layout::DEQUE);
        let ring = self.deque_ring(&deque);
        self.drop_ring_items(&ring, elem);
        self.free_deque(&ring, elem);
    }
}
