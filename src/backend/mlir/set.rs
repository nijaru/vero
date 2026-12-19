//! Shared native traversal over live hash-table entries. Borrowing visits use
//! the address of the resident tuple or field, not a reconstructed copy.
use super::map::{HASH, KEY, PAIR, VALUE};
use super::{Function, Span, Type, Value, VariantId, layout};
use crate::checked::{CheckedArgument, EntryVisit, FnId, MapDispatch, MapOp, ParamIntent, SetOp};

impl<'p> Function<'_, 'p> {
    pub(super) fn sequence_contains(
        &mut self,
        receiver: &'p crate::checked::CheckedExpr,
        target: &'p crate::checked::CheckedExpr,
        equal: FnId,
    ) -> Option<Value> {
        let view = self.sequence(receiver)?;
        let (base, len) = self.view_parts(&view);
        let target = self.address(target)?;
        let needle = self.read_argument_at(equal, 1, &target);
        let ir = self.ty(receiver.ty.element().unwrap());
        let no = self.int("i1", 0);
        let result = self.spill(&no);
        self.counted_until(&len, |this, index, end| {
            let ptr = this.element_ptr(&base, &ir, &index);
            let element = this.read_argument_at(equal, 0, &ptr);
            let hit = this.call(
                &format!("vero_fn_{}", equal.0),
                &[element, needle.clone()],
                "i1",
            );
            this.store(&result, &hit);
            let advance = this.label();
            this.conditional(&hit, end, advance);
            this.begin(advance);
        });
        Some(self.load(&result, "i1"))
    }

    pub(super) fn set_operation(
        &mut self,
        op: SetOp,
        dispatch: Option<MapDispatch>,
        args: &'p [CheckedArgument],
        ty: &Type,
        span: Span,
    ) -> Option<Value> {
        let map_op = match op {
            SetOp::Contains => MapOp::Contains,
            SetOp::Insert => MapOp::Insert,
            SetOp::TryInsert => MapOp::TryInsert,
            SetOp::Remove => MapOp::Remove,
        };
        self.hash_table_operation(map_op, dispatch, args, ty, span, true)
    }

    pub(super) fn hash_table_equal(
        &mut self,
        args: &'p [CheckedArgument],
        key_eq: FnId,
        value_eq: Option<FnId>,
    ) -> Option<Value> {
        let a = self.address(&args[0].value)?;
        let b = self.address(&args[1].value)?;
        let owner = &args[0].value.ty;
        let table = if value_eq.is_some() {
            owner
        } else {
            layout::field(self.module.program, owner, 0)
        };
        let Type::Map { key, value } = table else {
            unreachable!()
        };
        let slots = self.map_slots(key, value);
        let a_len = self.gep(&a, layout::MAP, "0, 1", "");
        let b_len = self.gep(&b, layout::MAP, "0, 1", "");
        let a_len = self.load(&a_len, "i64");
        let b_len = self.load(&b_len, "i64");
        let same = self.icmp("eq", &a_len, &b_len);
        self.choose(
            &same,
            "i1",
            |this| {
                let a = this.map_table(&a);
                let b = this.map_table(&b);
                let yes = this.int("i1", 1);
                let result = this.spill(&yes);
                this.map_visit_occupied(&a, &slots, |this, slot, end| {
                    let key = this.map_slot_field(&slot, &slots, KEY);
                    let hash = this.map_slot_field(&slot, &slots, HASH);
                    let hash = this.load(&hash, "i64");
                    let probe = this.map_probe(&b, &slots, &hash, Some((&key, key_eq)));
                    let null = this.zero("!llvm.ptr");
                    let found = this.icmp("ne", &probe.hit, &null);
                    let found = if let Some(eq) = value_eq {
                        this.choose(
                            &found,
                            "i1",
                            |this| {
                                let lhs = this.map_slot_field(&slot, &slots, VALUE);
                                let rhs = this.map_slot_field(&probe.hit, &slots, VALUE);
                                let lhs = this.read_argument_at(eq, 0, &lhs);
                                let rhs = this.read_argument_at(eq, 1, &rhs);
                                Some(this.call(&format!("vero_fn_{}", eq.0), &[lhs, rhs], "i1"))
                            },
                            |this| Some(this.int("i1", 0)),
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
                Some(this.load(&result, "i1"))
            },
            |this| Some(this.int("i1", 0)),
        )
    }

    pub(super) fn map_view(&mut self, args: &'p [CheckedArgument], ty: &Type) -> Option<Value> {
        let ptr = self.address(&args[0].value)?;
        let one = self.int("i64", 1);
        let span = self.view(&ptr, &one);
        let result = self.zero(&self.ty(ty));
        Some(self.insert(&result, 0, &span))
    }

    pub(super) fn hash_traverse(
        &mut self,
        args: &'p [CheckedArgument],
        item: EntryVisit,
        intent: ParamIntent,
        visit: Option<FnId>,
    ) -> Option<Value> {
        use EntryVisit::*;
        let receiver = &args[0].value;
        let visitor = &args[1].value;
        let receiver_ty = &receiver.ty;
        let map_ty = match item {
            Pair | EntryMut => receiver_ty,
            Set => layout::field(self.module.program, receiver_ty, 0),
            _ => {
                let Type::Span(elem) = layout::field(self.module.program, receiver_ty, 0) else {
                    unreachable!()
                };
                elem
            }
        };
        let Type::Map { key, value } = map_ty else {
            unreachable!()
        };
        let ptr = if intent == ParamIntent::Take {
            let owner = self.expr(receiver)?;
            self.spill(&owner)
        } else if matches!(item, Key | Value | ValueMut) {
            let wrapper = self.expr(receiver)?;
            let span = self.extract(&wrapper, 0, layout::VIEW);
            self.extract(&span, 0, "!llvm.ptr")
        } else {
            self.address(receiver)?
        };
        let callback = if visit.is_some() {
            self.address(visitor)?
        } else {
            self.read_operand(visitor)?
        };
        let ret = if let Some(id) = visit {
            &self.module.program.functions[id.0].return_ty
        } else {
            &visitor.ty.indirect_signature().result
        };
        let ret_ir = self.ty(ret);
        let table = self.map_table(&ptr);
        let slots = self.map_slots(key, value);
        let pair = Type::Tuple(vec![(**key).clone(), (**value).clone()]);
        self.map_visit_occupied(&table, &slots, |this, slot, end| {
            let mut operands = if let Some(id) = visit {
                this.closure_operands(&callback, &visitor.ty, id)
            } else {
                vec![]
            };
            let mut argument = |field, ty: &Type, intent| {
                let address = this.map_slot_field(&slot, &slots, field);
                let param = crate::checked::CheckedParam {
                    local: crate::checked::LocalId(0),
                    name: String::new(),
                    intent,
                    regions: vec![],
                    writeback_from: Vec::new(),
                    ty: ty.clone(),
                    span: receiver.span,
                };
                operands.push(if super::indirect(&param) {
                    address
                } else {
                    this.load(&address, &this.ty(ty))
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
            let result = if let Some(id) = visit {
                this.call(&format!("vero_fn_{}", id.0), &operands, &ret_ir)
            } else {
                this.indirect_callback(&callback, &visitor.ty, &operands, &ret_ir)
            };
            let advance = this.label();
            match ret {
                Type::Enum(control, _) => {
                    let stopped = this.tag_is(&result, VariantId::Enum(*control, 1));
                    this.conditional(&stopped, end, advance);
                }
                // retain borrows both fields for the predicate. Only after
                // that call may the exclusive traversal retire the slot.
                Type::Bool => {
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
