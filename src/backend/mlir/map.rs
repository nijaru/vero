//! Open addressing over monomorphic slots. Only occupied slots own a key and value.
use super::{Function, Type, UNIT, Value, VariantId, layout};
use crate::checked::{CallTarget, CheckedArgument, CheckedExprKind, FnId, MapDispatch, MapOp};

const PTR: &str = "!llvm.ptr";
const EMPTY: u8 = 0;
const OCCUPIED: u8 = 1;
const TOMBSTONE: u8 = 2;
// Each slot starts with next/previous pointers. The allocation ends with
// the same two links (a circular list sentinel) and a tombstone count.
const TRAILER_BYTES: u64 = 24;
const STATE: usize = 2;
pub(super) const HASH: usize = 3;
pub(super) const PAIR: usize = 4;
pub(super) const KEY: usize = 5;
pub(super) const VALUE: usize = 6;

pub(super) struct Table {
    pub data: Value,
    pub cap: Value,
}

pub(super) struct Probe {
    pub hit: Value,
    vacant: Value,
}

impl<'p> Function<'_, 'p> {
    pub(super) fn map_operation(
        &mut self,
        op: MapOp,
        dispatch: Option<MapDispatch>,
        args: &'p [CheckedArgument],
        ty: &Type,
    ) -> Option<Value> {
        self.hash_table_operation(op, dispatch, args, ty, false)
    }

    pub(super) fn hash_table_operation(
        &mut self,
        op: MapOp,
        dispatch: Option<MapDispatch>,
        args: &'p [CheckedArgument],
        ty: &Type,
        set: bool,
    ) -> Option<Value> {
        use MapOp::*;
        let map = self.address(&args[0].value)?;
        let owner = &args[0].value.ty;
        let owner = if set {
            layout::field(self.module.program, owner, 0)
        } else {
            owner
        };
        let Type::Map { key, value } = owner else {
            unreachable!()
        };
        let len_ptr = self.gep(&map, layout::MAP, "0, 1", "");
        let len = self.load(&len_ptr, "i64");
        let slots = self.map_slots(key, value);
        let table = self.map_table(&map);
        let dispatch = dispatch.expect("specialized Map key operations");
        let inserting = matches!(op, Insert | InsertRecover | EntryOrInsert);
        let borrowed_query = op == EntryOrInsert && args[1].value.ty != **key;
        let (lookup, incoming) = if inserting {
            // The ABI owns these arguments unless probing with a borrowed query.
            let v = if set {
                Some(self.unit())
            } else if op == EntryOrInsert
                && matches!(
                    args[2].value.kind,
                    CheckedExprKind::Call(CallTarget::Callable { .. }, _)
                )
            {
                None // Lazy factory invocation belongs to the miss path only.
            } else {
                Some(self.expr(&args[2].value)?)
            };
            if borrowed_query {
                let addr = self.address(&args[1].value)?;
                (addr, Some((None, v)))
            } else {
                let k = self.expr(&args[1].value)?;
                (self.spill(&k), Some((Some(k), v)))
            }
        } else {
            (self.address(&args[1].value)?, None)
        };
        let state = self.int("i64", 0xcbf29ce484222325u64);
        let accumulator = self.spill(&state);
        // Text's built-in Hash and Equal both use the immutable UTF-8 bytes.
        // Carry the borrowed view through the probe instead of rebuilding it
        // on every matching hash. Other keys retain their checked dispatch.
        let text = if **key == Type::Text {
            let view = if args[1].value.ty == Type::Str {
                self.load(&lookup, layout::VIEW)
            } else {
                let owner = self.load(&lookup, PTR);
                self.text_view(&owner)
            };
            let (data, len) = self.view_parts(&view);
            self.call("__vero_hash_write", &[accumulator.clone(), data, len], UNIT);
            Some(view)
        } else {
            self.hash_at(dispatch.hash, &lookup, &accumulator);
            None
        };
        let hash = self.load(&accumulator, "i64");
        let probe = self.probe_with_view(
            &table,
            &slots,
            &hash,
            Some((&lookup, dispatch.equal)),
            text.as_ref(),
        );
        let null = self.zero(PTR);
        let hit = self.icmp("ne", &probe.hit, &null);
        match op {
            Contains => Some(hit),
            Project | Get | Remove => self.choose(
                &hit,
                &self.ty(ty),
                |this| {
                    let place =
                        this.map_slot_field(&probe.hit, &slots, if set { KEY } else { VALUE });
                    if op == Project {
                        return Some(place);
                    }
                    let result = this.load(&place, &this.ty(if set { key } else { value }));
                    if op == Remove {
                        // Retire the owner before calling its destructor. The value
                        // has moved to the outgoing Some; only the key is destroyed.
                        this.map_retire(&map, &table, &slots, &probe.hit);
                        if !set {
                            let old_key = this.map_slot_field(&probe.hit, &slots, KEY);
                            this.drop_ptr(&old_key, key);
                        }
                    }
                    Some(this.sum(ty, VariantId::Some, &[(0, result)]))
                },
                |this| {
                    Some(if op == Project {
                        null
                    } else {
                        this.sum(ty, VariantId::None, &[])
                    })
                },
            ),
            EntryOrInsert => {
                let (k, v) = incoming.unwrap();
                let discard = |this: &mut Self| {
                    if let Some(v) = &v {
                        this.drop_value(v, value);
                    }
                    if !borrowed_query {
                        this.drop_ptr(&lookup, key);
                    }
                };
                self.choose(
                    &hit,
                    PTR,
                    |this| {
                        discard(this);
                        Some(this.map_slot_field(&probe.hit, &slots, VALUE))
                    },
                    |this| {
                        let insert_into_vacant = |this: &mut Self, owned_k: &Value| {
                            let slot =
                                this.map_vacant(&map, &table, &slots, &hash, &len, &probe.vacant);
                            let allocated = this.icmp("ne", &slot, &null);
                            this.choose(
                                &allocated,
                                PTR,
                                |this| {
                                    let v = match &v {
                                        Some(v) => v.clone(),
                                        None => this.expr(&args[2].value)?,
                                    };
                                    let field =
                                        this.map_write_entry(&slot, &slots, &hash, owned_k, &v);
                                    let one = this.int("i64", 1);
                                    let new_len = this.op("add", &len, &one);
                                    this.store(&len_ptr, &new_len);
                                    Some(field)
                                },
                                |this| {
                                    if borrowed_query {
                                        this.drop_value(owned_k, key);
                                    }
                                    discard(this);
                                    Some(null.clone())
                                },
                            )
                        };
                        if borrowed_query {
                            // Materialize owned Text from the borrowed Str only on a miss.
                            let view = text.as_ref().expect("borrowed Text query");
                            let text_slot = this.slot(PTR);
                            this.store(&text_slot, &null);
                            let (data, str_len) = this.view_parts(view);
                            let status = this.call(
                                "__vero_builder_push",
                                &[text_slot.clone(), data, str_len],
                                "i32",
                            );
                            let zero = this.int("i32", 0);
                            let ok = this.icmp("eq", &status, &zero);
                            this.choose(
                                &ok,
                                PTR,
                                |this| {
                                    let owned_k = this.load(&text_slot, PTR);
                                    insert_into_vacant(this, &owned_k)
                                },
                                |this| {
                                    discard(this);
                                    Some(null.clone())
                                },
                            )
                        } else {
                            insert_into_vacant(this, k.as_ref().unwrap())
                        }
                    },
                )
            }
            Insert | InsertRecover => {
                let (k, v) = incoming.unwrap();
                let k = k.unwrap();
                let v = v.unwrap();
                let slot = self.choose(
                    &hit,
                    PTR,
                    |this| {
                        this.map_drop_entry(&probe.hit, &slots, key, value);
                        Some(probe.hit)
                    },
                    |this| Some(this.map_vacant(&map, &table, &slots, &hash, &len, &probe.vacant)),
                )?;
                let null = self.zero(PTR);
                let accepted = self.icmp("ne", &slot, &null);
                let insert = |this: &mut Self| {
                    this.map_write_entry(&slot, &slots, &hash, &k, &v);
                    let zero = this.int("i64", 0);
                    let one = this.int("i64", 1);
                    let increment = this.select(&hit, &zero, &one);
                    let new_len = this.op("add", &len, &increment);
                    this.store(&len_ptr, &new_len);
                };
                self.choose(
                    &accepted,
                    &self.ty(ty),
                    |this| {
                        insert(this);
                        let fields = if set {
                            vec![(0, this.invert(&hit))]
                        } else {
                            vec![]
                        };
                        Some(this.sum(ty, VariantId::Ok, &fields))
                    },
                    |this| {
                        let Type::Result { err, .. } = ty else {
                            unreachable!()
                        };
                        if op == Insert {
                            this.drop_value(&v, value);
                            this.drop_value(&k, key);
                            let error = this.allocation_refused(err);
                            return Some(this.sum(ty, VariantId::Err, &[(0, error)]));
                        }
                        let error_ty = layout::field(this.module.program, err, 0);
                        let error = this.allocation_refused(error_ty);
                        let tuple = this.zero(&this.ty(err));
                        let tuple = this.insert(&tuple, 0, &error);
                        let tuple = this.insert(&tuple, 1, &k);
                        let tuple = if set {
                            tuple
                        } else {
                            this.insert(&tuple, 2, &v)
                        };
                        Some(this.sum(ty, VariantId::Err, &[(0, tuple)]))
                    },
                )
            }
        }
    }

    fn map_sentinel(&mut self, table: &Table, slots: &layout::Layout) -> Value {
        self.element_ptr(&table.data, &slots.ir, &table.cap)
    }

    fn map_deleted(&mut self, table: &Table, slots: &layout::Layout) -> Value {
        let sentinel = self.map_sentinel(table, slots);
        self.gep(&sentinel, PTR, "2", "")
    }

    fn map_link(&mut self, before: &Value, after: &Value) {
        self.store(before, after);
        let back = self.gep(after, PTR, "1", "");
        self.store(&back, before);
    }

    fn map_append(&mut self, table: &Table, slots: &layout::Layout, slot: &Value) {
        let sentinel = self.map_sentinel(table, slots);
        let back = self.gep(&sentinel, PTR, "1", "");
        let last = self.load(&back, PTR);
        self.map_link(&last, slot);
        self.map_link(slot, &sentinel);
    }

    // At most 1/2 live and 3/4 nonempty. Even if every new key lands on
    // an empty slot, capacity - len insertions need no rebuild. A same-size
    // rebuild discards at least 1/4 tableful of tombstones, amortizing it.
    fn map_limit(&mut self, table: &Table, slots: &layout::Layout) -> Value {
        let zero = self.int("i64", 0);
        let empty = self.icmp("eq", &table.cap, &zero);
        self.choose(
            &empty,
            "i64",
            |_| Some(zero),
            |this| {
                let ptr = this.map_deleted(table, slots);
                let deleted = this.load(&ptr, "i64");
                let one = this.int("i64", 1);
                let half = this.op("lshr", &table.cap, &one);
                let quarter = this.op("lshr", &half, &one);
                let limit = this.op("add", &half, &quarter);
                let available = this.op("sub", &limit, &deleted);
                let lower = this.icmp("ult", &available, &half);
                Some(this.select(&lower, &available, &half))
            },
        )
        .unwrap()
    }

    pub(super) fn map_capacity(
        &mut self,
        map: &Value,
        owner: &Type,
        additional: Option<&Value>,
    ) -> Value {
        let Type::Map { key, value } = owner else {
            unreachable!()
        };
        let slots = self.map_slots(key, value);
        let table = self.map_table(map);
        let limit = self.map_limit(&table, &slots);
        let Some(n) = additional else { return limit };
        let len = self.gep(map, layout::MAP, "0, 1", "");
        let len = self.load(&len, "i64");
        let required = self.op("add", &len, n);
        let fits = self.icmp("ule", &required, &limit);
        self.choose(
            &fits,
            "i1",
            |this| Some(this.boolean(true)),
            |this| Some(this.map_rebuild(map, &table, &slots, &required)),
        )
        .unwrap()
    }

    fn map_vacant(
        &mut self,
        map: &Value,
        table: &Table,
        slots: &layout::Layout,
        hash: &Value,
        len: &Value,
        vacant: &Value,
    ) -> Value {
        let one = self.int("i64", 1);
        let limit = self.map_limit(table, slots);
        let full = self.icmp("uge", len, &limit);
        self.choose(
            &full,
            PTR,
            |this| {
                let required = this.op("add", len, &one);
                let accepted = this.map_rebuild(map, table, slots, &required);
                this.choose(
                    &accepted,
                    PTR,
                    |this| {
                        let new = this.map_table(map);
                        let slot = this.map_probe(&new, slots, hash, None).vacant;
                        this.map_append(&new, slots, &slot);
                        Some(slot)
                    },
                    |this| Some(this.zero(PTR)),
                )
            },
            |this| {
                let state = this.map_slot_field(vacant, slots, STATE);
                let state = this.load(&state, "i8");
                let tombstone = this.int("i8", TOMBSTONE);
                let reused = this.icmp("eq", &state, &tombstone);
                let reused = this.cast("zext", &reused, "i64");
                let ptr = this.map_deleted(table, slots);
                let deleted = this.load(&ptr, "i64");
                let remaining = this.op("sub", &deleted, &reused);
                this.store(&ptr, &remaining);
                this.map_append(table, slots, vacant);
                Some(vacant.clone())
            },
        )
        .unwrap()
    }

    fn map_write_entry(
        &mut self,
        slot: &Value,
        slots: &layout::Layout,
        hash: &Value,
        key: &Value,
        value: &Value,
    ) -> Value {
        let hash_ptr = self.map_slot_field(slot, slots, HASH);
        let key_ptr = self.map_slot_field(slot, slots, KEY);
        let value_ptr = self.map_slot_field(slot, slots, VALUE);
        self.store(&hash_ptr, hash);
        self.store(&key_ptr, key);
        self.store(&value_ptr, value);
        self.map_set_state(slot, slots, OCCUPIED);
        value_ptr
    }

    pub(super) fn map_slots(&self, key: &Type, value: &Type) -> layout::Layout {
        let slots = layout::product(
            [
                Type::CaptureAddress,
                Type::CaptureAddress,
                Type::U8,
                Type::U64,
                Type::Tuple(vec![key.clone(), value.clone()]),
            ]
            .iter()
            .map(|ty| layout::of(self.module.program, ty)),
        );
        if slots.size > i64::MAX as u64 {
            self.module.oversized.set(true);
        }
        slots
    }

    pub(super) fn map_table(&mut self, map: &Value) -> Table {
        let data_ptr = self.gep(map, layout::MAP, "0, 0", "");
        let cap_ptr = self.gep(map, layout::MAP, "0, 2", "");
        Table {
            data: self.load(&data_ptr, PTR),
            cap: self.load(&cap_ptr, "i64"),
        }
    }

    pub(super) fn map_slot_field(
        &mut self,
        ptr: &Value,
        slots: &layout::Layout,
        index: usize,
    ) -> Value {
        let path = match index {
            KEY => format!("0, {PAIR}, 0"),
            VALUE => format!("0, {PAIR}, 1"),
            _ => format!("0, {index}"),
        };
        self.gep(ptr, &slots.ir, &path, "")
    }

    fn map_set_state(&mut self, slot: &Value, slots: &layout::Layout, state: u8) {
        let ptr = self.map_slot_field(slot, slots, STATE);
        let state = self.int("i8", state);
        self.store(&ptr, &state);
    }

    pub(super) fn map_probe(
        &mut self,
        table: &Table,
        slots: &layout::Layout,
        hash: &Value,
        lookup: Option<(&Value, FnId)>,
    ) -> Probe {
        self.probe_with_view(table, slots, hash, lookup, None)
    }

    fn probe_with_view(
        &mut self,
        table: &Table,
        slots: &layout::Layout,
        hash: &Value,
        lookup: Option<(&Value, FnId)>,
        text: Option<&Value>,
    ) -> Probe {
        let null = self.zero(PTR);
        let hit = self.spill(&null);
        let vacant = self.spill(&null);
        let one = self.int("i64", 1);
        let mask = self.op("sub", &table.cap, &one);
        self.counted_until(&table.cap, |this, step, done| {
            let index = this.op("add", hash, &step);
            let index = this.op("and", &index, &mask);
            let slot = this.element_ptr(&table.data, &slots.ir, &index);
            let tag = this.map_slot_field(&slot, slots, STATE);
            let state = this.load(&tag, "i8");
            let occupied = this.int("i8", OCCUPIED);
            let live = this.icmp("eq", &state, &occupied);
            let compare = this.label();
            let available = this.label();
            let next = this.label();
            this.conditional(&live, compare, available);
            this.begin(compare);
            if let Some((key, equal)) = lookup {
                let hash_ptr = this.map_slot_field(&slot, slots, HASH);
                let stored = this.load(&hash_ptr, "i64");
                let same_hash = this.icmp("eq", &stored, hash);
                let check = this.label();
                this.conditional(&same_hash, check, next);
                this.begin(check);
                let stored_key = this.map_slot_field(&slot, slots, KEY);
                let same_key = if let Some(view) = text {
                    let owner = this.load(&stored_key, PTR);
                    let stored = this.text_view(&owner);
                    let (a, n) = this.view_parts(&stored);
                    let (b, m) = this.view_parts(view);
                    let cmp = this.call("__vero_compare_bytes", &[a, n, b, m], "i32");
                    let zero = this.int("i32", 0);
                    this.icmp("eq", &cmp, &zero)
                } else {
                    let a = this.read_argument_at(equal, 0, &stored_key);
                    let b = this.read_argument_at(equal, 1, key);
                    this.call_fn(equal, &[a, b], "i1")
                };
                let found = this.label();
                this.conditional(&same_key, found, next);
                this.begin(found);
                this.store(&hit, &slot);
                this.jump(done);
            } else {
                this.jump(next);
            }
            this.begin(available);
            let earlier = this.load(&vacant, PTR);
            let first = this.icmp("eq", &earlier, &null);
            let candidate = this.select(&first, &slot, &earlier);
            this.store(&vacant, &candidate);
            let empty = this.int("i8", EMPTY);
            let stop = this.icmp("eq", &state, &empty);
            this.conditional(&stop, done, next);
            this.begin(next);
        });
        Probe {
            hit: self.load(&hit, PTR),
            vacant: self.load(&vacant, PTR),
        }
    }

    fn map_bytes(&mut self, cap: &Value, slots: &layout::Layout) -> Value {
        let stride = self.int("i64", slots.size);
        let size = self.op("mul", cap, &stride);
        let trailer = self.int("i64", TRAILER_BYTES);
        self.op("add", &size, &trailer)
    }

    fn map_rebuild(
        &mut self,
        map: &Value,
        old: &Table,
        slots: &layout::Layout,
        required: &Value,
    ) -> Value {
        self.module.alloc_zeroed = true;
        let live = self.rounded_capacity(required);
        let max = self.int("i64", (i64::MAX as u64 - TRAILER_BYTES) / slots.size / 2);
        let fits = self.icmp("ule", &live, &max);
        let null = self.zero(PTR);
        self.choose(
            &fits,
            "i1",
            |this| {
                let needed = this.op("add", &live, &live);
                let grow = this.icmp("ugt", &needed, &old.cap);
                let cap = this.select(&grow, &needed, &old.cap);
                let size = this.map_bytes(&cap, slots);
                let align = this.int("i64", slots.align);
                let data = this.call("__vero_alloc_zeroed", &[size, align], PTR);
                let allocated = this.icmp("ne", &data, &null);
                this.choose(
                    &allocated,
                    "i1",
                    |this| {
                        let new = Table { data, cap };
                        let sentinel = this.map_sentinel(&new, slots);
                        this.map_link(&sentinel, &sentinel);
                        this.map_each_occupied(old, slots, |this, slot| {
                            let address = this.map_slot_field(&slot, slots, HASH);
                            let hash = this.load(&address, "i64");
                            let target = this.map_probe(&new, slots, &hash, None).vacant;
                            let entry = this.load(&slot, &slots.ir);
                            this.store(&target, &entry);
                            this.map_append(&new, slots, &target);
                        });
                        this.map_free(old, slots);
                        let data_ptr = this.gep(map, layout::MAP, "0, 0", "");
                        let cap_ptr = this.gep(map, layout::MAP, "0, 2", "");
                        this.store(&data_ptr, &new.data);
                        this.store(&cap_ptr, &new.cap);
                        Some(this.boolean(true))
                    },
                    |this| Some(this.boolean(false)),
                )
            },
            |this| Some(this.boolean(false)),
        )
        .unwrap()
    }

    fn map_each_occupied(
        &mut self,
        table: &Table,
        slots: &layout::Layout,
        visit: impl FnOnce(&mut Self, Value),
    ) {
        self.map_visit_occupied(table, slots, |this, slot, _| visit(this, slot));
    }

    pub(super) fn map_visit_occupied(
        &mut self,
        table: &Table,
        slots: &layout::Layout,
        visit: impl FnOnce(&mut Self, Value, usize),
    ) {
        let start = self.label();
        let head = self.label();
        let step = self.label();
        let end = self.label();
        let zero = self.int("i64", 0);
        let empty = self.icmp("eq", &table.cap, &zero);
        self.conditional(&empty, end, start);
        self.begin(start);
        let sentinel = self.map_sentinel(table, slots);
        let first = self.load(&sentinel, PTR);
        let cursor = self.spill(&first);
        self.jump(head);
        self.begin(head);
        let slot = self.load(&cursor, PTR);
        let done = self.icmp("eq", &slot, &sentinel);
        self.conditional(&done, end, step);
        self.begin(step);
        // Taking and retaining visits can unlink the current entry.
        let next = self.load(&slot, PTR);
        self.store(&cursor, &next);
        visit(self, slot, end);
        if self.live {
            self.jump(head);
        }
        self.begin(end);
    }

    fn map_free(&mut self, table: &Table, slots: &layout::Layout) {
        let size = self.map_bytes(&table.cap, slots);
        let align = self.int("i64", slots.align);
        self.call("__vero_dealloc", &[table.data.clone(), size, align], UNIT);
    }

    pub(super) fn map_retire(
        &mut self,
        map: &Value,
        table: &Table,
        slots: &layout::Layout,
        slot: &Value,
    ) {
        let back = self.gep(slot, PTR, "1", "");
        let prev = self.load(&back, PTR);
        let next = self.load(slot, PTR);
        self.map_link(&prev, &next);
        self.map_set_state(slot, slots, TOMBSTONE);
        let one = self.int("i64", 1);
        let len_ptr = self.gep(map, layout::MAP, "0, 1", "");
        let len = self.load(&len_ptr, "i64");
        let remaining = self.op("sub", &len, &one);
        self.store(&len_ptr, &remaining);
        let deleted = self.map_deleted(table, slots);
        let count = self.load(&deleted, "i64");
        let count = self.op("add", &count, &one);
        self.store(&deleted, &count);
    }

    pub(super) fn clear_map(&mut self, map: &Value, owner: &Type) {
        let Type::Map { key, value } = owner else {
            unreachable!()
        };
        let table = self.map_table(map);
        let slots = self.map_slots(key, value);
        let zero = self.int("i64", 0);
        let len = self.gep(map, layout::MAP, "0, 1", "");
        self.store(&len, &zero);
        // Empty slots terminate a probe: reset tombstones too, even if the
        // table already has zero live entries. An unallocated map has no counter.
        let allocated = self.icmp("ne", &table.cap, &zero);
        let reset = self.label();
        let done = self.label();
        self.conditional(&allocated, reset, done);
        self.begin(reset);
        let sentinel = self.map_sentinel(&table, &slots);
        self.map_link(&sentinel, &sentinel);
        let deleted = self.map_deleted(&table, &slots);
        self.store(&deleted, &zero);
        self.counted(&table.cap, |this, i| {
            let slot = this.element_ptr(&table.data, &slots.ir, &i);
            let tag = this.map_slot_field(&slot, &slots, STATE);
            let state = this.load(&tag, "i8");
            this.map_set_state(&slot, &slots, EMPTY);
            let occupied = this.int("i8", OCCUPIED);
            let live = this.icmp("eq", &state, &occupied);
            let drop = this.label();
            let next = this.label();
            this.conditional(&live, drop, next);
            this.begin(drop);
            this.map_drop_entry(&slot, &slots, key, value);
            this.jump(next);
            this.begin(next);
        });
        self.jump(done);
        self.begin(done);
    }

    pub(super) fn map_drop_entry(
        &mut self,
        slot: &Value,
        slots: &layout::Layout,
        key: &Type,
        value: &Type,
    ) {
        let vp = self.map_slot_field(slot, slots, VALUE);
        let kp = self.map_slot_field(slot, slots, KEY);
        self.drop_ptr(&vp, value);
        self.drop_ptr(&kp, key);
    }

    pub(super) fn drop_map(&mut self, map: &Value, key: &Type, value: &Type) {
        let slots = self.map_slots(key, value);
        let table = self.map_table(map);
        if self.module.drop_id(key).is_some() || self.module.drop_id(value).is_some() {
            self.map_each_occupied(&table, &slots, |this, slot| {
                this.map_drop_entry(&slot, &slots, key, value)
            });
        }
        self.map_free(&table, &slots);
    }
}
