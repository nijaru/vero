//! Shared native traversal over live hash-table entries. Borrowing visits use
//! the address of the resident tuple or field, not a reconstructed copy.
use super::map::{HASH, KEY, PAIR, VALUE};
use super::*;
use crate::checked::{EntryVisit, FnId, MapDispatch, MapOp, ParamIntent, SetOp};

impl Cursor<'_, '_> {
    pub(super) fn set_operation(
        &mut self,
        op: SetOp,
        dispatch: Option<MapDispatch>,
        args: &[Argument],
        ty: &Type,
    ) -> Option<Value> {
        let map_op = match op {
            SetOp::Contains => MapOp::Contains,
            SetOp::Insert => MapOp::Insert,
            SetOp::InsertRecover => MapOp::InsertRecover,
            SetOp::Remove => MapOp::Remove,
        };
        self.hash_table_operation(map_op, dispatch, args, ty, true)
    }

    pub(super) fn hash_table_equal(
        &mut self,
        args: &[Argument],
        key_eq: FnId,
        value_eq: Option<FnId>,
    ) -> Option<Value> {
        let a = args[0].ptr.clone();
        let b = args[1].ptr.clone();
        let owner = &args[0].ty;
        let table = if value_eq.is_some() {
            owner
        } else {
            &field_type(self.module.program, owner, 0)
        };
        let Type::Map { key, value } = table else {
            unreachable!()
        };
        let slots = self.map_slots(key, value);
        let a_len = self.field(&a, &map_ty(), 1);
        let b_len = self.field(&b, &map_ty(), 1);
        let a_len = self.load(&a_len, LlvmType::I64);
        let b_len = self.load(&b_len, LlvmType::I64);
        let same = self.icmp("eq", &a_len, &b_len);
        self.choose(
            &same,
            LlvmType::I1,
            |this| {
                let a = this.map_table(&a);
                let b = this.map_table(&b);
                let yes = Value::int(1, i128::from(1));
                let result = this.spill(&yes);
                this.map_visit_occupied(&a, &slots, |this, slot, end| {
                    let key = this.map_slot_field(&slot, &slots, KEY);
                    let hash = this.map_slot_field(&slot, &slots, HASH);
                    let hash = this.load(&hash, LlvmType::I64);
                    let probe =
                        this.map_probe(&b, &slots, &hash, (&key, key_eq), None, MapOp::Contains);
                    let null = this.zero(PTR);
                    let found = this.icmp("ne", &probe.hit, &null);
                    let found = if let Some(eq) = value_eq {
                        this.choose(
                            &found,
                            LlvmType::I1,
                            |this| {
                                let lhs = this.map_slot_field(&slot, &slots, VALUE);
                                let rhs = this.map_slot_field(&probe.hit, &slots, VALUE);
                                let lhs = this.read_argument_at(eq, 0, &lhs);
                                let rhs = this.read_argument_at(eq, 1, &rhs);
                                Some(this.call_fn(eq, &[lhs, rhs], LlvmType::I1))
                            },
                            |_| Some(Value::bool(false)),
                        )
                        .unwrap()
                    } else {
                        found
                    };
                    this.store(&result, &found);
                    let advance = this.label();
                    this.conditional(&found, advance, end);
                    this.begin(advance);
                });
                Some(this.load(&result, LlvmType::I1))
            },
            |_| Some(Value::bool(false)),
        )
    }

    pub(super) fn map_view(&mut self, args: &[Argument], ty: &Type) -> Option<Value> {
        let ptr = args[0].ptr.clone();
        let one = Value::int(64, i128::from(1));
        let span = self.view(&ptr, &one);
        let result = self.zero(self.ty(ty));
        Some(self.insert(&result, 0, &span))
    }

    pub(super) fn hash_traverse(
        &mut self,
        args: &[Argument],
        item: EntryVisit,
        intent: ParamIntent,
        callback: &Callback,
    ) -> Option<Value> {
        use EntryVisit::*;
        let receiver = &args[0];

        let receiver_ty = &receiver.ty;
        let field = field_type(self.module.program, receiver_ty, 0);
        let owner_ty = match item {
            Pair | EntryMut => receiver_ty,
            Set => &field,
            _ => {
                let Type::Span(elem) = &field else {
                    unreachable!()
                };
                elem
            }
        };
        let Type::Map { key, value } = owner_ty else {
            unreachable!()
        };
        let ptr = if intent == ParamIntent::Take {
            let owner = self.value(receiver);
            self.spill(&owner)
        } else if matches!(item, Key | Value | ValueMut) {
            let wrapper = self.value(receiver);
            let span = self.extract(&wrapper, 0, self.ty(&Type::Str));
            self.extract(&span, 0, PTR)
        } else {
            receiver.ptr.clone()
        };
        let table = self.map_table(&ptr);
        let slots = self.map_slots(key, value);
        let pair = Type::Tuple(vec![(**key).clone(), (**value).clone()]);
        self.map_visit_occupied(&table, &slots, |this, slot, end| {
            let mut operands = Vec::new();
            let mut argument = |field, ty: &Type, intent| {
                let address = this.map_slot_field(&slot, &slots, field);
                operands.push(if layout::indirect_input(intent, ty) {
                    address
                } else {
                    this.load(&address, this.ty(ty))
                });
            };
            match item {
                Pair => argument(PAIR, &pair, intent),
                Key | Set => argument(KEY, key, intent),
                Value | ValueMut => argument(VALUE, value, intent),
                EntryMut => {
                    argument(KEY, key, ParamIntent::Read);
                    argument(VALUE, value, intent);
                }
            }
            if intent == ParamIntent::Take {
                this.map_retire(&ptr, &table, &slots, &slot);
            }
            let result = callback.call(this.module, this.f, this.bb, &operands);
            let advance = this.label();
            match result.ty {
                LlvmType::Struct(_) => {
                    let tag = this.extract(&result, 0, LlvmType::I32);
                    let stopped = this.icmp("eq", &tag, &LlvmVal::int(32, 1));
                    this.conditional(&stopped, end, advance);
                }
                // retain borrows both fields for the predicate. Only after
                // that call may the exclusive traversal retire the slot.
                LlvmType::I1 => {
                    let remove = this.label();
                    this.conditional(&result, advance, remove);
                    this.begin(remove);
                    this.map_retire(&ptr, &table, &slots, &slot);
                    this.map_drop_entry(&slot, &slots, key, value);
                    this.jump(advance);
                }
                _ => unreachable!("checked hash traversal result"),
            }
            this.begin(advance);
        });
        if intent == ParamIntent::Take {
            self.drop_map(&ptr, key, value);
        }
        Some(self.unit())
    }
}
