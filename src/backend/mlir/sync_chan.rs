use super::{Function, Type, UNIT, Value, VariantId, layout};
use crate::checked::{CheckedArgument, HostedSyncOp, SyncKind};

const PTR: &str = "!llvm.ptr";
pub(super) const RUNTIME: &str = r#"  llvm.func @__vero_mutex_new(i64, i64, !llvm.ptr) -> !llvm.ptr
  llvm.func @__vero_mutex_payload(!llvm.ptr) -> !llvm.ptr
  llvm.func @__vero_mutex_lock(!llvm.ptr, i1) -> i1
  llvm.func @__vero_mutex_unlock(!llvm.ptr)
  llvm.func @__vero_mutex_drop(!llvm.ptr)
  llvm.func @__vero_channel_bounded(i64, i64, i64, !llvm.ptr, !llvm.ptr) -> i8
  llvm.func @__vero_channel_send(!llvm.ptr, !llvm.ptr, i1) -> i8
  llvm.func @__vero_channel_recv(!llvm.ptr, !llvm.ptr, i1) -> i8
  llvm.func @__vero_sender_clone(!llvm.ptr)
  llvm.func @__vero_sender_close(!llvm.ptr)
  llvm.func @__vero_receiver_close(!llvm.ptr)
  llvm.func @__vero_receiver_drop(!llvm.ptr)
  llvm.func @__vero_available_parallelism() -> i64
"#;

impl<'p> Function<'_, 'p> {
    pub(super) fn hosted_sync_operation(
        &mut self,
        op: HostedSyncOp,
        args: &'p [CheckedArgument],
        ty: &Type,
    ) -> Option<Value> {
        use HostedSyncOp::*;
        self.module.hosted_sync_runtime = true;
        if op == AvailableParallelism {
            return Some(self.call("__vero_available_parallelism", &[], "i64"));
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
                let acquired = self.call("__vero_mutex_lock", &[first.clone(), try_only], "i1");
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
                    "i8",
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
                let status = self.call("__vero_channel_send", &[first, ptr, try_only], "i8");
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
                let status =
                    self.call("__vero_channel_recv", &[first, out.clone(), try_only], "i8");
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
                let status =
                    self.call("__vero_channel_recv", &[first, out.clone(), try_only], "i8");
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
            AvailableParallelism => unreachable!(),
        }
    }

    fn sync_status(&mut self, status: &Value, expected: u8) -> Value {
        let expected = self.int("i8", expected);
        self.icmp("eq", status, &expected)
    }

    fn sync_storage(&mut self, elem: &Type) -> [Value; 3] {
        let elem_layout = layout::of(self.module.program, elem);
        [
            self.int("i64", elem_layout.size),
            self.int("i64", elem_layout.align),
            self.drop_address(elem),
        ]
    }

    pub(super) fn drop_hosted_sync(&mut self, ptr: &Value, kind: SyncKind) {
        self.module.hosted_sync_runtime = true;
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
