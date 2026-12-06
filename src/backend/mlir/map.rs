//! Open addressing over monomorphic slots. Only occupied slots own a key and value.
use super::{Function, Span, Type, UNIT, Value, VariantId, layout};
use crate::checked::{CheckedArgument, FnId, MapDispatch, MapOp};

const PTR: &str = "!llvm.ptr";
const EMPTY: u8 = 0;
const OCCUPIED: u8 = 1;
const TOMBSTONE: u8 = 2;
const STATE: usize = 0;
const HASH: usize = 1;
const KEY: usize = 2;
const VALUE: usize = 3;

struct Table {
    data: Value,
    cap: Value,
}

struct Probe {
    hit: Value,
    vacant: Value,
}

impl<'p> Function<'_, 'p> {
    pub(super) fn map_operation(
        &mut self,
        op: MapOp,
        dispatch: Option<MapDispatch>,
        args: &'p [CheckedArgument],
        ty: &Type,
        span: Span,
    ) -> Option<Value> {
        use MapOp::*;
        if op == New {
            return Some(self.zero(layout::MAP));
        }
        let map = self.address(&args[0].value)?;
        let Type::Map { key, value } = &args[0].value.ty else {
            unreachable!()
        };
        let len_ptr = self.gep(&map, layout::MAP, "0, 1", "");
        let len = self.load(&len_ptr, "i64");
        if op == Len {
            return Some(len);
        }
        let slots = self.map_slots(key, value);
        let table = self.map_table(&map);
        let dispatch = dispatch.expect("specialized Map key operations");
        let inserting = matches!(op, Insert | TryInsert);
        let (lookup, incoming) = if inserting {
            // The ABI owns these arguments. Move out of the intrinsic's local
            // flags before storing or returning them (no cleanup on a trap).
            let k = self.expr(&args[1].value)?;
            let v = self.expr(&args[2].value)?;
            (self.spill(&k), Some((k, v)))
        } else {
            (self.address(&args[1].value)?, None)
        };
        let state = self.int("i64", 0xcbf29ce484222325u64);
        let accumulator = self.spill(&state);
        self.hash_at(dispatch.hash, &lookup, &accumulator);
        let hash = self.load(&accumulator, "i64");
        let probe = self.map_probe(&table, &slots, &hash, Some((&lookup, dispatch.equal)));
        let null = self.zero(PTR);
        let hit = self.icmp("ne", &probe.hit, &null);
        match op {
            Contains => Some(hit),
            Project | Get | Remove => self.choose(
                &hit,
                &self.ty(ty),
                |this| {
                    let place = this.map_slot_field(&probe.hit, &slots, VALUE);
                    if op == Project {
                        return Some(place);
                    }
                    let result = this.load(&place, &this.ty(value));
                    if op == Remove {
                        // Retire the owner before calling its destructor. The value
                        // has moved to the outgoing Some; only the key is destroyed.
                        this.map_set_state(&probe.hit, &slots, TOMBSTONE);
                        let one = this.int("i64", 1);
                        let remaining = this.op("sub", &len, &one);
                        this.store(&len_ptr, &remaining);
                        let old_key = this.map_slot_field(&probe.hit, &slots, KEY);
                        this.drop_ptr(&old_key, key);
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
            Insert | TryInsert => {
                let (k, v) = incoming.unwrap();
                let slot = self.choose(
                    &hit,
                    PTR,
                    |this| {
                        this.map_drop_entry(&probe.hit, &slots, key, value);
                        Some(probe.hit)
                    },
                    |this| {
                        // Keep at least half of the table available. Tombstones
                        // don't count as live entries and can be reused in place.
                        let one = this.int("i64", 1);
                        let half = this.op("lshr", &table.cap, &one);
                        let full = this.icmp("uge", &len, &half);
                        this.choose(
                            &full,
                            PTR,
                            |this| Some(this.map_grow(&map, &table, &slots, &hash)),
                            |_| Some(probe.vacant),
                        )
                    },
                )?;
                let null = self.zero(PTR);
                let accepted = self.icmp("ne", &slot, &null);
                if op == Insert {
                    self.require(&accepted, span, "Map allocation refused");
                }
                let insert = |this: &mut Self| {
                    let hash_ptr = this.map_slot_field(&slot, &slots, HASH);
                    let key_ptr = this.map_slot_field(&slot, &slots, KEY);
                    let val_ptr = this.map_slot_field(&slot, &slots, VALUE);
                    this.store(&hash_ptr, &hash);
                    this.store(&key_ptr, &k);
                    this.store(&val_ptr, &v);
                    this.map_set_state(&slot, &slots, OCCUPIED);
                    let zero = this.int("i64", 0);
                    let one = this.int("i64", 1);
                    let increment = this.select(&hit, &zero, &one);
                    let new_len = this.op("add", &len, &increment);
                    this.store(&len_ptr, &new_len);
                };
                if op == Insert {
                    insert(self);
                    Some(self.unit())
                } else {
                    self.choose(
                        &accepted,
                        &self.ty(ty),
                        |this| {
                            insert(this);
                            Some(this.sum(ty, VariantId::Ok, &[]))
                        },
                        |this| {
                            let Type::Result { err, .. } = ty else {
                                unreachable!()
                            };
                            let error_ty = layout::field(this.module.program, err, 0);
                            let refused = layout::variants(this.module.program, error_ty)[0];
                            let error = this.sum(error_ty, refused, &[]);
                            let tuple = this.zero(&this.ty(err));
                            let tuple = this.insert(&tuple, 0, &error);
                            let tuple = this.insert(&tuple, 1, &k);
                            let tuple = this.insert(&tuple, 2, &v);
                            Some(this.sum(ty, VariantId::Err, &[(0, tuple)]))
                        },
                    )
                }
            }
            New | Len => unreachable!(),
        }
    }

    fn map_slots(&self, key: &Type, value: &Type) -> layout::Layout {
        let slots = layout::product(
            [Type::U8, Type::U64, key.clone(), value.clone()]
                .iter()
                .map(|ty| layout::of(self.module.program, ty)),
        );
        if slots.size > i64::MAX as u64 {
            self.module.oversized.set(true);
        }
        slots
    }

    fn map_table(&mut self, map: &Value) -> Table {
        let data_ptr = self.gep(map, layout::MAP, "0, 0", "");
        let cap_ptr = self.gep(map, layout::MAP, "0, 2", "");
        Table {
            data: self.load(&data_ptr, PTR),
            cap: self.load(&cap_ptr, "i64"),
        }
    }

    fn map_slot_field(&mut self, ptr: &Value, slots: &layout::Layout, index: usize) -> Value {
        self.gep(ptr, &slots.ir, &format!("0, {index}"), "")
    }

    fn map_set_state(&mut self, slot: &Value, slots: &layout::Layout, state: u8) {
        let ptr = self.map_slot_field(slot, slots, STATE);
        let state = self.int("i8", state);
        self.store(&ptr, &state);
    }

    fn map_probe(
        &mut self,
        table: &Table,
        slots: &layout::Layout,
        hash: &Value,
        lookup: Option<(&Value, FnId)>,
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
                let a = this.read_argument_at(equal, 0, &stored_key);
                let b = this.read_argument_at(equal, 1, key);
                let same_key = this.call(&format!("vero_fn_{}", equal.0), &[a, b], "i1");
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

    fn map_grow(
        &mut self,
        map: &Value,
        old: &Table,
        slots: &layout::Layout,
        incoming_hash: &Value,
    ) -> Value {
        self.module.alloc_zeroed = true;
        let zero = self.int("i64", 0);
        let eight = self.int("i64", 8);
        let empty = self.icmp("eq", &old.cap, &zero);
        // An allocated capacity is bounded by isize::MAX / stride (stride >= 16).
        let doubled = self.op("add", &old.cap, &old.cap);
        let cap = self.select(&empty, &eight, &doubled);
        let max = self.int("i64", i64::MAX as u64 / slots.size);
        let fits = self.icmp("ule", &cap, &max);
        let null = self.zero(PTR);
        self.choose(
            &fits,
            PTR,
            |this| {
                let stride = this.int("i64", slots.size);
                let size = this.op("mul", &cap, &stride);
                let align = this.int("i64", slots.align);
                let data = this.call("__vero_alloc_zeroed", &[size, align], PTR);
                let allocated = this.icmp("ne", &data, &null);
                this.choose(
                    &allocated,
                    PTR,
                    |this| {
                        let new = Table { data, cap };
                        this.map_each_occupied(old, slots, |this, slot| {
                            let address = this.map_slot_field(&slot, slots, HASH);
                            let hash = this.load(&address, "i64");
                            let target = this.map_probe(&new, slots, &hash, None).vacant;
                            let entry = this.load(&slot, &slots.ir);
                            this.store(&target, &entry);
                        });
                        this.map_free(old, slots);
                        let data_ptr = this.gep(map, layout::MAP, "0, 0", "");
                        let cap_ptr = this.gep(map, layout::MAP, "0, 2", "");
                        this.store(&data_ptr, &new.data);
                        this.store(&cap_ptr, &new.cap);
                        Some(this.map_probe(&new, slots, incoming_hash, None).vacant)
                    },
                    |_| Some(null.clone()),
                )
            },
            |_| Some(null.clone()),
        )
        .unwrap()
    }

    fn map_each_occupied(
        &mut self,
        table: &Table,
        slots: &layout::Layout,
        visit: impl FnOnce(&mut Self, Value),
    ) {
        self.counted(&table.cap, |this, index| {
            let slot = this.element_ptr(&table.data, &slots.ir, &index);
            let state_ptr = this.map_slot_field(&slot, slots, STATE);
            let state = this.load(&state_ptr, "i8");
            let occupied = this.int("i8", OCCUPIED);
            let live = this.icmp("eq", &state, &occupied);
            let yes = this.label();
            let next = this.label();
            this.conditional(&live, yes, next);
            this.begin(yes);
            visit(this, slot);
            this.jump(next);
            this.begin(next);
        });
    }

    fn map_free(&mut self, table: &Table, slots: &layout::Layout) {
        let stride = self.int("i64", slots.size);
        let size = self.op("mul", &table.cap, &stride);
        let align = self.int("i64", slots.align);
        self.call("__vero_dealloc", &[table.data.clone(), size, align], UNIT);
    }

    fn map_drop_entry(&mut self, slot: &Value, slots: &layout::Layout, key: &Type, value: &Type) {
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
