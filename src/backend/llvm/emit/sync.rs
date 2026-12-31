use super::runtime::*;
use super::*;
use crate::checked::{AtomicOp, HostedSyncOp, SyncKind, SyncOp};
impl Host<'_, '_> {
    pub(super) fn sync_operation(
        &mut self,
        op: SyncOp,
        args: &[Argument],
        ty: &Type,
    ) -> Option<Value> {
        use SyncOp::*;
        if let Hosted(op) = op {
            return self.hosted_sync_operation(op, args, ty);
        }
        let value = &args[0].value;
        match op {
            Hosted(_) => unreachable!(),
            AtomicNew => {
                let item = self.expr(value)?;
                if value.ty == Type::Bool {
                    Some(self.cast("zext", &item, &LlvmType::I8))
                } else {
                    Some(item)
                }
            }
            Atomic(op) => self.atomic_operation(op, args, ty),
            NewRecover => {
                let item = self.expr(value)?;
                let elem = layout_of(self.module.program, &value.ty);
                let Type::Result { ok, .. } = ty else {
                    unreachable!()
                };
                let Type::Sync(kind, _) = ok.as_ref() else {
                    unreachable!("checked reference-counted constructor")
                };
                let size = self.int(&LlvmType::I64, elem.size);
                let align = self.int(&LlvmType::I64, elem.align);
                let header = self.call("__vero_rc_new", &[size, align], PTR);
                let null = self.zero(PTR);
                let accepted = self.icmp("ne", &header, &null);
                self.choose(
                    &accepted,
                    &self.ty(ty),
                    |this| {
                        this.pin_rc(*kind);
                        let payload = this.rc_payload(&header, elem.align);
                        this.store(&payload, &item);
                        Some(this.sum(ty, VariantId::Ok, &[(0, header)]))
                    },
                    |this| Some(this.unaccepted_item(ty, &item)),
                )
            }
            Inspect | Share | Downgrade | Upgrade => {
                let Type::Sync(kind, elem) = &value.ty else {
                    unreachable!()
                };
                let header = self.expr(value)?;
                match op {
                    Inspect => {
                        Some(self.rc_payload(&header, layout_of(self.module.program, elem).align))
                    }
                    Share | Downgrade => {
                        let weak =
                            op == Downgrade || matches!(kind, SyncKind::Weak | SyncKind::ArcWeak);
                        self.rc_update(&header, *kind, u8::from(weak));
                        self.pin_rc(*kind);
                        Some(header)
                    }
                    Upgrade => {
                        let alive = self.rc_update(&header, *kind, 2);
                        self.choose(
                            &alive,
                            &self.ty(ty),
                            |this| {
                                this.pin_rc(*kind);
                                Some(this.sum(ty, VariantId::Some, &[(0, header)]))
                            },
                            |this| Some(this.sum(ty, VariantId::None, &[])),
                        )
                    }
                    _ => unreachable!(),
                }
            }
        }
    }

    fn atomic_operation(&mut self, op: AtomicOp, args: &[Argument], ty: &Type) -> Option<Value> {
        use AtomicOp::*;
        let receiver = &args[0].value;
        let Type::Sync(SyncKind::Atomic, elem) = &receiver.ty else {
            unreachable!()
        };
        let ptr = self.address(receiver)?;
        let width = self.int(&LlvmType::I8, layout_of(self.module.program, elem).size);
        let operation = self.int(&LlvmType::I8, op as u8);
        let bits = |this: &mut Self, i: usize| {
            let value = this.expr(&args[i].value)?;
            Some(if value.ty == *PTR {
                this.cast("ptrtoint", &value, &LlvmType::I64)
            } else if value.ty == LlvmType::I64 {
                value
            } else {
                this.cast("zext", &value, &LlvmType::I64)
            })
        };
        let data = if op == Load {
            self.int(&LlvmType::I64, 0)
        } else {
            bits(self, 1usize)?
        };
        let desired = if op == CompareExchange {
            bits(self, 2usize)?
        } else {
            self.int(&LlvmType::I64, 0)
        };
        let order_index = match op {
            Load => 1,
            CompareExchange => 3,
            _ => 2,
        };
        let order = self.expr(&args[order_index].value)?;
        let order = self.extract(&order, 0, &LlvmType::I32);
        let failure = if op == CompareExchange {
            let value = self.expr(&args[4].value)?;
            self.extract(&value, 0, &LlvmType::I32)
        } else {
            self.int(&LlvmType::I32, 0)
        };
        let old = self.call(
            "__vero_atomic",
            &[ptr, width, operation, data.clone(), desired, order, failure],
            &LlvmType::I64,
        );
        if op == Store {
            return Some(self.unit());
        }
        let ir = self.ty(elem);
        let item = if ir == *PTR {
            self.cast("inttoptr", &old, PTR)
        } else if ir == LlvmType::I64 {
            old.clone()
        } else {
            self.cast("trunc", &old, &ir)
        };
        if op != CompareExchange {
            return Some(item);
        }
        let success = self.icmp("eq", &old, &data);
        self.choose(
            &success,
            &self.ty(ty),
            |this| Some(this.sum(ty, VariantId::Ok, &[(0, item.clone())])),
            |this| Some(this.sum(ty, VariantId::Err, &[(0, item.clone())])),
        )
    }

    fn rc_payload(&mut self, header: &Value, alignment: u64) -> Value {
        let align = self.int(&LlvmType::I64, alignment);
        self.call("__vero_rc_payload", &[header.clone(), align], PTR)
    }

    fn rc_update(&mut self, header: &Value, kind: SyncKind, op: u8) -> Value {
        let atomic = self.boolean(matches!(kind, SyncKind::Arc | SyncKind::ArcWeak));
        let op = self.int(&LlvmType::I8, op);
        self.call(
            "__vero_rc_update",
            &[header.clone(), atomic, op],
            &LlvmType::I1,
        )
    }

    fn pin_rc(&mut self, kind: SyncKind) {
        // One pin per live worker-local handle. Moves preserve this pin;
        // borrowed places rely on the backing handle's lifetime proof.
        if matches!(kind, SyncKind::Shared | SyncKind::Weak) {
            self.call("__vero_sched_pin", &[], UNIT);
        }
    }

    pub(super) fn drop_sync(&mut self, ptr: &Value, kind: SyncKind, elem: &Type) {
        if matches!(
            kind,
            SyncKind::Mutex | SyncKind::MutexGuard | SyncKind::Sender | SyncKind::Receiver
        ) {
            self.drop_hosted_sync(ptr, kind);
            return;
        }
        let header = self.load(ptr, PTR);
        let done = self.label();
        if matches!(kind, SyncKind::Shared | SyncKind::Arc) {
            let last = self.rc_update(&header, kind, 3);
            let destroy = self.label();
            self.conditional(&last, destroy, done);
            self.begin(destroy);
            let alignment = layout_of(self.module.program, elem).align;
            let payload = self.rc_payload(&header, alignment);
            self.drop_ptr(&payload, elem);
            // Keep the implicit weak reference through destruction. A weak
            // handle released by the payload cannot free this block early.
        }
        let last = self.rc_update(&header, kind, 4);
        let free = self.label();
        self.conditional(&last, free, done);
        self.begin(free);
        let elem = layout_of(self.module.program, elem);
        let size = self.int(&LlvmType::I64, elem.size);
        let align = self.int(&LlvmType::I64, elem.align);
        self.call("__vero_rc_free", &[header, size, align], UNIT);
        self.jump(done);
        self.begin(done);
        if matches!(kind, SyncKind::Shared | SyncKind::Weak) {
            self.call("__vero_sched_unpin", &[], UNIT);
        }
    }
}
impl Host<'_, '_> {
    pub(super) fn hosted_sync_operation(
        &mut self,
        op: HostedSyncOp,
        args: &[Argument],
        ty: &Type,
    ) -> Option<Value> {
        use HostedSyncOp::*;
        if op == Checkpoint {
            let completed = self.call("__vero_checkpoint", &[], &LlvmType::I1);
            return self.cancellable_result(ty, &completed);
        }
        if op == AvailableParallelism {
            return Some(self.call("__vero_available_parallelism", &[], &LlvmType::I64));
        }
        let receiver = &args[0].value;
        let first = self.expr(receiver)?;
        match op {
            MutexNewRecover => {
                let [size, align, drop] = self.sync_storage(&receiver.ty);
                let mutex = self.call("__vero_mutex_new", &[size, align, drop], PTR);
                let null = self.zero(PTR);
                let accepted = self.icmp("ne", &mutex, &null);
                self.choose(
                    &accepted,
                    &self.ty(ty),
                    |this| {
                        let payload =
                            this.call("__vero_mutex_payload", std::slice::from_ref(&mutex), PTR);
                        this.store(&payload, &first);
                        Some(this.sum(ty, VariantId::Ok, &[(0, mutex)]))
                    },
                    |this| Some(this.unaccepted_item(ty, &first)),
                )
            }
            Lock | TryLock => {
                let try_only = self.boolean(op == TryLock);
                let acquired = self.call(
                    "__vero_mutex_lock",
                    &[first.clone(), try_only],
                    &LlvmType::I1,
                );
                if op == Lock {
                    Some(first)
                } else {
                    self.choose(
                        &acquired,
                        &self.ty(ty),
                        |this| Some(this.sum(ty, VariantId::Some, &[(0, first)])),
                        |this| Some(this.sum(ty, VariantId::None, &[])),
                    )
                }
            }
            GuardPayload => Some(self.call("__vero_mutex_payload", &[first], PTR)),
            Unlock | CloseSender | CloseReceiver | CloneSender => {
                let symbol = match op {
                    Unlock => "__vero_mutex_unlock",
                    CloseSender => "__vero_sender_close",
                    CloseReceiver => "__vero_receiver_close",
                    CloneSender => "__vero_sender_clone",
                    _ => unreachable!(),
                };
                self.call(symbol, std::slice::from_ref(&first), UNIT);
                Some(if op == CloneSender {
                    first
                } else {
                    self.unit()
                })
            }
            Bounded => {
                let Type::Result { ok, err } = ty else {
                    unreachable!()
                };
                let Type::Tuple(endpoints) = ok.as_ref() else {
                    unreachable!()
                };
                let Type::Sync(SyncKind::Sender, elem) = &endpoints[0] else {
                    unreachable!()
                };
                let [size, align, drop] = self.sync_storage(elem);
                let out = self.slot(PTR);
                let status = self.call(
                    "__vero_channel_bounded",
                    &[first, size, align, drop, out.clone()],
                    &LlvmType::I8,
                );
                let accepted = self.sync_status(&status, 0);
                self.choose(
                    &accepted,
                    &self.ty(ty),
                    |this| {
                        let channel = this.load(&out, PTR);
                        let endpoints = this.zero(&this.ty(ok));
                        let endpoints = this.insert(&endpoints, 0, &channel);
                        let endpoints = this.insert(&endpoints, 1, &channel);
                        Some(this.sum(ty, VariantId::Ok, &[(0, endpoints)]))
                    },
                    |this| {
                        let invalid = this.sync_status(&status, 1);
                        let Type::Enum(id, _) = **err else {
                            unreachable!()
                        };
                        let error = this.choose(
                            &invalid,
                            &this.ty(err),
                            |this| Some(this.sum(err, VariantId::Enum(id, 0), &[])),
                            |this| Some(this.sum(err, VariantId::Enum(id, 1), &[])),
                        )?;
                        Some(this.sum(ty, VariantId::Err, &[(0, error)]))
                    },
                )
            }
            Send | TrySend => {
                let Type::Result { err, .. } = ty else {
                    unreachable!()
                };
                // The argument is taken once. On refusal the untouched value
                // goes into SendError / TrySendError; on success the ring owns its bytes.
                let item = self.expr(&args[1].value)?;
                let ptr = self.spill(&item);
                let try_only = self.boolean(op == TrySend);
                let status = self.call(
                    "__vero_channel_send",
                    &[first, ptr, try_only],
                    &LlvmType::I8,
                );
                let accepted = self.sync_status(&status, 0);
                self.choose(
                    &accepted,
                    &self.ty(ty),
                    |this| Some(this.sum(ty, VariantId::Ok, &[])),
                    |this| {
                        let closed = this.sync_status(&status, 1);
                        let Type::Enum(id, _) = **err else {
                            unreachable!()
                        };
                        let error = this.choose(
                            &closed,
                            &this.ty(err),
                            |this| {
                                Some(this.sum(err, VariantId::Enum(id, 0), &[(0, item.clone())]))
                            },
                            |this| {
                                Some(this.sum(err, VariantId::Enum(id, 1), &[(0, item.clone())]))
                            },
                        )?;
                        Some(this.sum(ty, VariantId::Err, &[(0, error)]))
                    },
                )
            }
            Recv => {
                let Type::Result { ok, err } = ty else {
                    unreachable!()
                };
                let Type::Option(elem) = ok.as_ref() else {
                    unreachable!()
                };
                let ir = self.ty(elem);
                let out = self.slot(&ir);
                let try_only = self.boolean(false);
                let status = self.call(
                    "__vero_channel_recv",
                    &[first, out.clone(), try_only],
                    &LlvmType::I8,
                );
                let cancelled = self.sync_status(&status, 2);
                self.choose(
                    &cancelled,
                    &self.ty(ty),
                    |this| {
                        let Type::Enum(id, _) = **err else {
                            unreachable!()
                        };
                        let error = this.sum(err, VariantId::Enum(id, 0), &[]);
                        Some(this.sum(ty, VariantId::Err, &[(0, error)]))
                    },
                    |this| {
                        let received = this.sync_status(&status, 0);
                        let item = this.choose(
                            &received,
                            &this.ty(ok),
                            |this| {
                                let item = this.load(&out, &ir);
                                Some(this.sum(ok, VariantId::Some, &[(0, item)]))
                            },
                            |this| Some(this.sum(ok, VariantId::None, &[])),
                        )?;
                        Some(this.sum(ty, VariantId::Ok, &[(0, item)]))
                    },
                )
            }
            TryRecv => {
                let Type::Result { ok, err } = ty else {
                    unreachable!()
                };
                let ir = self.ty(ok);
                let out = self.slot(&ir);
                let try_only = self.boolean(true);
                let status = self.call(
                    "__vero_channel_recv",
                    &[first, out.clone(), try_only],
                    &LlvmType::I8,
                );
                let received = self.sync_status(&status, 0);
                self.choose(
                    &received,
                    &self.ty(ty),
                    |this| {
                        let item = this.load(&out, &ir);
                        Some(this.sum(ty, VariantId::Ok, &[(0, item)]))
                    },
                    |this| {
                        let closed = this.sync_status(&status, 1);
                        let Type::Enum(id, _) = **err else {
                            unreachable!()
                        };
                        let error = this.choose(
                            &closed,
                            &this.ty(err),
                            |this| Some(this.sum(err, VariantId::Enum(id, 0), &[])),
                            |this| Some(this.sum(err, VariantId::Enum(id, 1), &[])),
                        )?;
                        Some(this.sum(ty, VariantId::Err, &[(0, error)]))
                    },
                )
            }
            AvailableParallelism | Checkpoint => unreachable!(),
        }
    }

    fn sync_status(&mut self, status: &Value, expected: u8) -> Value {
        let expected = self.int(&LlvmType::I8, expected);
        self.icmp("eq", status, &expected)
    }

    fn sync_storage(&mut self, elem: &Type) -> [Value; 3] {
        let elem_layout = layout_of(self.module.program, elem);
        [
            self.int(&LlvmType::I64, elem_layout.size),
            self.int(&LlvmType::I64, elem_layout.align),
            self.drop_address(elem),
        ]
    }

    pub(super) fn drop_hosted_sync(&mut self, ptr: &Value, kind: SyncKind) {
        let handle = self.load(ptr, PTR);
        let symbol = match kind {
            SyncKind::Mutex => "__vero_mutex_drop",
            SyncKind::MutexGuard => "__vero_mutex_unlock",
            SyncKind::Sender => "__vero_sender_close",
            SyncKind::Receiver => "__vero_receiver_drop",
            _ => unreachable!("hosted sync owner"),
        };
        self.call(symbol, &[handle], UNIT);
    }
}
impl Host<'_, '_> {
    pub(super) fn unaccepted_item(&mut self, ty: &Type, item: &Value) -> Value {
        let Type::Result { err, .. } = ty else {
            unreachable!("fallible allocation")
        };
        let error_ty = &field_type(self.module.program, err, 0);
        let refused = super::super::layout::variants(self.module.program, error_ty)[0];
        let error = self.sum(error_ty, refused, &[]);
        let tuple = self.zero(&self.ty(err));
        let tuple = self.insert(&tuple, 0, &error);
        let tuple = self.insert(&tuple, 1, item);
        self.sum(ty, VariantId::Err, &[(0, tuple)])
    }
}
