//! Stable slot indices in a growable contiguous allocation. Tokens are
//! `identity:10 | generation:8 | index:14` (high to low). Identity zero and
//! generation zero are never issued. Reuse is LIFO; retired slots never enter
//! the free list. Neither relocation nor moving the pool changes its identity.
//! The descriptor packs identity:10 | generation floor:8 | highest issued:8.
//! On drop only generations above *every* previously issued token are safe.
use super::{Function, PoolKind, Type, UNIT, Value, VariantId, layout};
use crate::checked::{CheckedArgument, PoolOp};

const PTR: &str = "!llvm.ptr";
const INDEX_BITS: u32 = 14;
const GENERATION_BITS: u32 = 8;
const MAX_SLOTS: u32 = 1 << INDEX_BITS;
const _: () = assert!(MAX_SLOTS <= u16::MAX as u32);
const MAX_GENERATION: u8 = u8::MAX;
const ID_SHIFT: u32 = INDEX_BITS + GENERATION_BITS;

// Pool descriptor fields. The free-list links are 1-based (0 = end).
const DATA: usize = 0;
const IDENTITY: usize = 1;
const CAPACITY: usize = 2;
// A slot index or count needs at most 15 bits. Keep the high-water mark
// and free-list head in the low halves; their high halves count retired
// and reusable slots respectively. No scan or extra allocation on reserve.
const USED: usize = 3;
const FREE: usize = 4;
// Slot fields and states. Fresh, zeroed slots are free with generation zero.
const STATE: usize = 0;
const GEN: usize = 1;
const NEXT: usize = 2;
const PAYLOAD: usize = 3;
const OCCUPIED: u8 = 1;
const RETIRED: u8 = 2;

impl<'p> Function<'_, 'p> {
    pub(super) fn empty_pool(&mut self) -> Value {
        self.module.uses_pool_identity = true;
        let identity = self.call("__vero_pool_next_id", &[], "i32");
        let empty = self.zero(layout::POOL);
        self.insert(&empty, IDENTITY, &identity)
    }

    pub(super) fn pool_len(&mut self, pool: &Value) -> Value {
        let used = self.pool_member(pool, USED);
        let (used, retired) = self.pool_pair(&used);
        let free = self.pool_member(pool, FREE);
        let (_, free) = self.pool_pair(&free);
        let occupied = self.op("sub", &used, &retired);
        let live = self.op("sub", &occupied, &free);
        self.cast("zext", &live, "i64")
    }

    pub(super) fn pool_operation(
        &mut self,
        op: PoolOp,
        args: &'p [CheckedArgument],
        ty: &Type,
    ) -> Option<Value> {
        let pool = self.address(&args[0].value)?;
        let Type::Pool(PoolKind::Pool, item) = &args[0].value.ty else {
            unreachable!();
        };
        let slots = self.pool_slots(item);
        if op == PoolOp::InsertRecover {
            // The take parameter moves into either the slot or the error.
            let item = self.expr(&args[1].value)?;
            return self.pool_insert(&pool, &slots, &item, ty);
        }
        let token = self.expr(&args[1].value)?;
        let slot = self.pool_lookup(&pool, &slots, &token)?;
        let null = self.zero(PTR);
        let found = self.icmp("ne", &slot, &null);
        self.choose(
            &found,
            &self.ty(ty),
            |this| {
                let payload = this.pool_field(&slot, &slots, PAYLOAD);
                if op == PoolOp::Project {
                    return Some(payload);
                }
                let value = if op == PoolOp::Remove {
                    let value = this.load(&payload, &this.ty(item));
                    let index = this.pool_index(&token);
                    this.pool_invalidate(&pool, &slots, &slot, &index);
                    value
                } else {
                    payload
                };
                Some(this.sum(ty, VariantId::Some, &[(0, value)]))
            },
            |this| {
                Some(if op == PoolOp::Project {
                    null
                } else {
                    this.sum(ty, VariantId::None, &[])
                })
            },
        )
    }

    fn pool_pair(&mut self, ptr: &Value) -> (Value, Value) {
        let packed = self.load(ptr, "i32");
        let mask = self.int("i32", u16::MAX);
        let shift = self.int("i32", 16);
        (
            self.op("and", &packed, &mask),
            self.op("lshr", &packed, &shift),
        )
    }

    fn store_pool_pair(&mut self, ptr: &Value, low: &Value, high: &Value) {
        let shift = self.int("i32", 16);
        let high = self.op("shl", high, &shift);
        let packed = self.op("or", low, &high);
        self.store(ptr, &packed);
    }

    pub(super) fn pool_capacity(
        &mut self,
        pool: &Value,
        item: &Type,
        additional: Option<&Value>,
        construct: bool,
    ) -> Value {
        let cap_ptr = self.pool_member(pool, CAPACITY);
        let cap = self.load(&cap_ptr, "i32");
        let used_ptr = self.pool_member(pool, USED);
        let (used, retired) = self.pool_pair(&used_ptr);
        let Some(n) = additional else {
            let usable = self.op("sub", &cap, &retired);
            return self.cast("zext", &usable, "i64");
        };
        let free_ptr = self.pool_member(pool, FREE);
        let (_, free) = self.pool_pair(&free_ptr);
        let occupied = self.op("sub", &used, &free); // live + retired
        let occupied = self.cast("zext", &occupied, "i64");
        let required = self.op("add", &occupied, n);
        let physical = self.cast("zext", &cap, "i64");
        let fits = self.icmp("ule", &required, &physical);
        let slots = self.pool_slots(item);
        let identity_ptr = self.pool_member(pool, IDENTITY);
        let zero = self.int("i32", 0);
        let ready = self
            .choose(
                &fits,
                "i1",
                |this| Some(this.boolean(true)),
                |this| {
                    let limit = this.int("i64", MAX_SLOTS);
                    let mut valid = this.icmp("ule", &required, &limit);
                    if !construct {
                        let identity = this.load(&identity_ptr, "i32");
                        let identified = this.icmp("ne", &identity, &zero);
                        valid = this.op("and", &valid, &identified);
                    }
                    this.choose(
                        &valid,
                        "i1",
                        |this| {
                            let count = this.rounded_capacity(&required);
                            let grown = this.cast("trunc", &count, "i32");
                            let data = this.pool_grow(pool, &slots, &cap, &grown)?;
                            let null = this.zero(PTR);
                            Some(this.icmp("ne", &data, &null))
                        },
                        |this| Some(this.boolean(false)),
                    )
                },
            )
            .unwrap();
        if !construct {
            return ready;
        }
        // Acquire the identity lease only after successful allocation.
        self.module.uses_pool_identity = true;
        self.choose(
            &ready,
            "i1",
            |this| {
                let id = this.call("__vero_pool_next_id", &[], "i32");
                this.store(&identity_ptr, &id);
                let identified = this.icmp("ne", &id, &zero);
                let none = this.int("i64", 0);
                let empty = this.icmp("eq", n, &none);
                let accepted = this.op("or", &identified, &empty);
                this.choose(
                    &accepted,
                    "i1",
                    |this| Some(this.boolean(true)),
                    |this| {
                        this.drop_pool(pool, item);
                        Some(this.boolean(false))
                    },
                )
            },
            |this| Some(this.boolean(false)),
        )
        .unwrap()
    }

    fn pool_slots(&self, item: &Type) -> layout::Layout {
        let slots = layout::product(
            [&Type::U8, &Type::U8, &Type::U32, item]
                .into_iter()
                .map(|ty| layout::of(self.module.program, ty)),
        );
        if slots.size > i64::MAX as u64 {
            self.module.oversized.set(true);
        }
        slots
    }

    fn pool_member(&mut self, pool: &Value, field: usize) -> Value {
        self.gep(pool, layout::POOL, &format!("0, {field}"), "")
    }

    fn pool_field(&mut self, slot: &Value, slots: &layout::Layout, field: usize) -> Value {
        self.gep(slot, &slots.ir, &format!("0, {field}"), "")
    }

    fn pool_index(&mut self, token: &Value) -> Value {
        let mask = self.int("i32", MAX_SLOTS - 1);
        self.op("and", token, &mask)
    }

    fn pool_lookup(
        &mut self,
        pool: &Value,
        slots: &layout::Layout,
        token: &Value,
    ) -> Option<Value> {
        let identity_ptr = self.pool_member(pool, IDENTITY);
        let identity = self.load(&identity_ptr, "i32");
        let lease_shift = self.int("i32", 16);
        let identity = self.op("lshr", &identity, &lease_shift);
        let shift = self.int("i32", ID_SHIFT);
        let token_identity = self.op("lshr", token, &shift);
        let same = self.icmp("eq", &token_identity, &identity);
        let zero = self.int("i32", 0);
        let identified = self.icmp("ne", &identity, &zero);
        let same = self.op("and", &same, &identified);
        let index = self.pool_index(token);
        let cap_ptr = self.pool_member(pool, CAPACITY);
        let cap = self.load(&cap_ptr, "i32");
        let in_bounds = self.icmp("ult", &index, &cap);
        let valid = self.op("and", &same, &in_bounds);
        let null = self.zero(PTR);
        self.choose(
            &valid,
            PTR,
            |this| {
                let data_ptr = this.pool_member(pool, DATA);
                let data = this.load(&data_ptr, PTR);
                let slot = this.element_ptr(&data, &slots.ir, &index);
                let state_ptr = this.pool_field(&slot, slots, STATE);
                let state = this.load(&state_ptr, "i8");
                let occupied = this.int("i8", OCCUPIED);
                let live = this.icmp("eq", &state, &occupied);
                let gen_ptr = this.pool_field(&slot, slots, GEN);
                let generation = this.load(&gen_ptr, "i8");
                let shift = this.int("i32", INDEX_BITS);
                let shifted = this.op("lshr", token, &shift);
                let token_generation = this.cast("trunc", &shifted, "i8");
                let current = this.icmp("eq", &token_generation, &generation);
                let hit = this.op("and", &live, &current);
                Some(this.select(&hit, &slot, &null))
            },
            |_| Some(null.clone()),
        )
    }

    fn pool_invalidate(
        &mut self,
        pool: &Value,
        slots: &layout::Layout,
        slot: &Value,
        index: &Value,
    ) {
        let gen_ptr = self.pool_field(slot, slots, GEN);
        let generation = self.load(&gen_ptr, "i8");
        let max = self.int("i8", MAX_GENERATION);
        let retire = self.icmp("eq", &generation, &max);
        let state_ptr = self.pool_field(slot, slots, STATE);
        let retired = self.label();
        let reuse = self.label();
        let done = self.label();
        self.conditional(&retire, retired, reuse);
        self.begin(retired);
        let state = self.int("i8", RETIRED);
        self.store(&state_ptr, &state);
        let used_ptr = self.pool_member(pool, USED);
        let (used, retired) = self.pool_pair(&used_ptr);
        let one = self.int("i32", 1);
        let retired = self.op("add", &retired, &one);
        self.store_pool_pair(&used_ptr, &used, &retired);
        self.jump(done);
        self.begin(reuse);
        let one = self.int("i8", 1);
        let generation = self.op("add", &generation, &one);
        self.store(&gen_ptr, &generation);
        let free_state = self.int("i8", 0);
        self.store(&state_ptr, &free_state);
        let free_ptr = self.pool_member(pool, FREE);
        let (old_head, free) = self.pool_pair(&free_ptr);
        let next_ptr = self.pool_field(slot, slots, NEXT);
        self.store(&next_ptr, &old_head);
        let one = self.int("i32", 1);
        let head = self.op("add", index, &one);
        let free = self.op("add", &free, &one);
        self.store_pool_pair(&free_ptr, &head, &free);
        self.jump(done);
        self.begin(done);
    }

    fn pool_insert(
        &mut self,
        pool: &Value,
        slots: &layout::Layout,
        item: &Value,
        ty: &Type,
    ) -> Option<Value> {
        let identity_ptr = self.pool_member(pool, IDENTITY);
        let identity = self.load(&identity_ptr, "i32");
        let zero = self.int("i32", 0);
        let identified = self.icmp("ne", &identity, &zero);
        let free_ptr = self.pool_member(pool, FREE);
        let (head, free) = self.pool_pair(&free_ptr);
        let reuse = self.icmp("ne", &head, &zero);
        let used_ptr = self.pool_member(pool, USED);
        let (used, retired) = self.pool_pair(&used_ptr);
        let limit = self.int("i32", MAX_SLOTS);
        let can_extend = self.icmp("ult", &used, &limit);
        let available = self.op("or", &reuse, &can_extend);
        let safe = self.op("and", &identified, &available);
        self.choose(
            &safe,
            &self.ty(ty),
            |this| {
                let cap_ptr = this.pool_member(pool, CAPACITY);
                let cap = this.load(&cap_ptr, "i32");
                let data_ptr = this.pool_member(pool, DATA);
                let old = this.load(&data_ptr, PTR);
                let space = this.icmp("ult", &used, &cap);
                let space = this.op("or", &space, &reuse);
                let data = this.choose(
                    &space,
                    PTR,
                    |_| Some(old.clone()),
                    |this| {
                        let empty = this.icmp("eq", &cap, &zero);
                        let initial = this.int("i32", 8);
                        let doubled = this.op("add", &cap, &cap);
                        let grown = this.select(&empty, &initial, &doubled);
                        this.pool_grow(pool, slots, &cap, &grown)
                    },
                )?;
                let null = this.zero(PTR);
                let allocated = this.icmp("ne", &data, &null);
                this.choose(
                    &allocated,
                    &this.ty(ty),
                    |this| {
                        let one = this.int("i32", 1);
                        let free_index = this.op("sub", &head, &one);
                        let index = this.select(&reuse, &free_index, &used);
                        let slot = this.element_ptr(&data, &slots.ir, &index);
                        let next_ptr = this.pool_field(&slot, slots, NEXT);
                        let next = this.load(&next_ptr, "i32");
                        let head = this.select(&reuse, &next, &head);
                        let consumed = this.cast("zext", &reuse, "i32");
                        let free = this.op("sub", &free, &consumed);
                        this.store_pool_pair(&free_ptr, &head, &free);
                        let extended = this.op("add", &used, &one);
                        let used = this.select(&reuse, &used, &extended);
                        this.store_pool_pair(&used_ptr, &used, &retired);
                        let gen_ptr = this.pool_field(&slot, slots, GEN);
                        let old_gen = this.load(&gen_ptr, "i8");
                        let shift = this.int("i32", GENERATION_BITS);
                        let floor = this.op("lshr", &identity, &shift);
                        let first = this.cast("trunc", &floor, "i8");
                        let generation = this.select(&reuse, &old_gen, &first);
                        this.store(&gen_ptr, &generation);
                        let highest = this.cast("trunc", &identity, "i8");
                        let advance = this.icmp("ugt", &generation, &highest);
                        // New slots start at the floor and reuse advances by one.
                        let increment = this.cast("zext", &advance, "i32");
                        let lease = this.op("add", &identity, &increment);
                        this.store(&identity_ptr, &lease);
                        let payload = this.pool_field(&slot, slots, PAYLOAD);
                        this.store(&payload, item);
                        let state_ptr = this.pool_field(&slot, slots, STATE);
                        let occupied = this.int("i8", OCCUPIED);
                        this.store(&state_ptr, &occupied);
                        let generation = this.cast("zext", &generation, "i32");
                        let gen_shift = this.int("i32", INDEX_BITS);
                        let id_shift = this.int("i32", ID_SHIFT);
                        let gen_bits = this.op("shl", &generation, &gen_shift);
                        let lease_shift = this.int("i32", 16);
                        let id = this.op("lshr", &identity, &lease_shift);
                        let id_bits = this.op("shl", &id, &id_shift);
                        let token = this.op("or", &id_bits, &gen_bits);
                        let token = this.op("or", &token, &index);
                        Some(this.sum(ty, VariantId::Ok, &[(0, token)]))
                    },
                    |this| Some(this.pool_refusal(ty, item, 0)),
                )
            },
            |this| Some(this.pool_refusal(ty, item, 1)),
        )
    }

    fn pool_refusal(&mut self, ty: &Type, item: &Value, reason: usize) -> Value {
        let Type::Result { err, .. } = ty else {
            unreachable!()
        };
        let error = layout::field(self.module.program, err, 0);
        let variant = layout::variants(self.module.program, error)[reason];
        let error = self.sum(error, variant, &[]);
        let tuple = self.zero(&self.ty(err));
        let tuple = self.insert(&tuple, 0, &error);
        let tuple = self.insert(&tuple, 1, item);
        self.sum(ty, VariantId::Err, &[(0, tuple)])
    }

    fn pool_grow(
        &mut self,
        pool: &Value,
        slots: &layout::Layout,
        cap: &Value,
        grown: &Value,
    ) -> Option<Value> {
        self.module.alloc_zeroed = true;
        let cap_ptr = self.pool_member(pool, CAPACITY);
        let data_ptr = self.pool_member(pool, DATA);
        let old = self.load(&data_ptr, PTR);
        let count = self.cast("zext", grown, "i64");
        let max = self.int("i64", i64::MAX as u64 / slots.size);
        let fits = self.icmp("ule", &count, &max);
        let null = self.zero(PTR);
        self.choose(
            &fits,
            PTR,
            |this| {
                let stride = this.int("i64", slots.size);
                let size = this.op("mul", &count, &stride);
                let align = this.int("i64", slots.align);
                let data = this.call("__vero_alloc_zeroed", &[size, align], PTR);
                let allocated = this.icmp("ne", &data, &null);
                let yes = this.label();
                let done = this.label();
                this.conditional(&allocated, yes, done);
                this.begin(yes);
                let count = this.cast("zext", cap, "i64");
                this.copy_elements(&data, &old, &count, slots.size);
                this.pool_free(slots, &old, cap);
                this.store(&data_ptr, &data);
                this.store(&cap_ptr, grown);
                this.jump(done);
                this.begin(done);
                Some(data)
            },
            |_| Some(null.clone()),
        )
    }

    fn pool_free(&mut self, slots: &layout::Layout, data: &Value, cap: &Value) {
        let cap = self.cast("zext", cap, "i64");
        let stride = self.int("i64", slots.size);
        let size = self.op("mul", &cap, &stride);
        let align = self.int("i64", slots.align);
        self.call("__vero_dealloc", &[data.clone(), size, align], UNIT);
    }

    pub(super) fn visit_pool(
        &mut self,
        pool: &Value,
        item: &Type,
        taking: bool,
        visit: impl FnOnce(&mut Self, Value) -> Value,
    ) {
        let slots = self.pool_slots(item);
        let data_ptr = self.pool_member(pool, DATA);
        let data = self.load(&data_ptr, PTR);
        let used_ptr = self.pool_member(pool, USED);
        let (used, _) = self.pool_pair(&used_ptr);
        let count = self.cast("zext", &used, "i64");
        self.counted_until(&count, |this, i, end| {
            let slot = this.element_ptr(&data, &slots.ir, &i);
            let state_ptr = this.pool_field(&slot, &slots, STATE);
            let state = this.load(&state_ptr, "i8");
            let occupied = this.int("i8", OCCUPIED);
            let live = this.icmp("eq", &state, &occupied);
            let yes = this.label();
            let next = this.label();
            this.conditional(&live, yes, next);
            this.begin(yes);
            if taking {
                // The owner is consumed: no free-list rebuild is necessary.
                let vacant = this.int("i8", 0);
                this.store(&state_ptr, &vacant);
            }
            let payload = this.pool_field(&slot, &slots, PAYLOAD);
            let stopped = visit(this, payload);
            this.conditional(&stopped, end, next);
            this.begin(next);
        });
        if taking {
            self.drop_pool(pool, item);
        }
    }

    pub(super) fn drop_pool(&mut self, pool: &Value, item: &Type) {
        self.destroy_pool(pool, item, true);
    }

    pub(super) fn clear_pool(&mut self, pool: &Value, item: &Type) {
        self.destroy_pool(pool, item, false);
    }

    fn destroy_pool(&mut self, pool: &Value, item: &Type, release: bool) {
        let slots = self.pool_slots(item);
        let data_ptr = self.pool_member(pool, DATA);
        let data = self.load(&data_ptr, PTR);
        if !release || self.module.drop_id(item).is_some() {
            let used_ptr = self.pool_member(pool, USED);
            let (used, _) = self.pool_pair(&used_ptr);
            let count = self.cast("zext", &used, "i64");
            self.counted(&count, |this, i| {
                let slot = this.element_ptr(&data, &slots.ir, &i);
                let state_ptr = this.pool_field(&slot, &slots, STATE);
                let state = this.load(&state_ptr, "i8");
                let occupied = this.int("i8", OCCUPIED);
                let live = this.icmp("eq", &state, &occupied);
                let yes = this.label();
                let next = this.label();
                this.conditional(&live, yes, next);
                this.begin(yes);
                if !release {
                    // Preserve the generation history, including retired slots.
                    let index = this.cast("trunc", &i, "i32");
                    this.pool_invalidate(pool, &slots, &slot, &index);
                }
                let payload = this.pool_field(&slot, &slots, PAYLOAD);
                this.drop_ptr(&payload, item);
                this.jump(next);
                this.begin(next);
            });
        }
        if !release {
            return;
        }
        let cap_ptr = self.pool_member(pool, CAPACITY);
        let cap = self.load(&cap_ptr, "i32");
        self.pool_free(&slots, &data, &cap);
        self.module.uses_pool_identity = true;
        let lease = self.pool_member(pool, IDENTITY);
        let lease = self.load(&lease, "i32");
        self.call("__vero_pool_release_id", &[lease], UNIT);
    }
}
