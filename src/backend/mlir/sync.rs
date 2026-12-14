use super::{Function, Span, Type, UNIT, Value, VariantId, layout};
use crate::checked::{AtomicOp, CheckedArgument, SyncKind, SyncOp};

const PTR: &str = "!llvm.ptr";
pub(super) const RUNTIME: &str = r#"  llvm.func @__vero_atomic(!llvm.ptr, i8, i8, i64, i64, i32, i32) -> i64
  llvm.func @__vero_rc_new(i64, i64) -> !llvm.ptr
  llvm.func @__vero_rc_payload(!llvm.ptr, i64) -> !llvm.ptr
  llvm.func @__vero_rc_update(!llvm.ptr, i1, i8) -> i1
  llvm.func @__vero_rc_free(!llvm.ptr, i64, i64)
"#;

impl<'p> Function<'_, 'p> {
    pub(super) fn sync_operation(
        &mut self,
        op: SyncOp,
        args: &'p [CheckedArgument],
        ty: &Type,
        span: Span,
    ) -> Option<Value> {
        use SyncOp::*;
        let value = &args[0].value;
        match op {
            Hosted(op) => self.hosted_sync_operation(op, args, ty, span),
            AtomicNew => {
                let item = self.expr(value)?;
                if value.ty == Type::Bool {
                    Some(self.value("i8", format!("llvm.zext {} : i1 to i8", item.name)))
                } else {
                    Some(item)
                }
            }
            Atomic(op) => self.atomic_operation(op, args, ty),
            New | TryNew => {
                self.module.sync_runtime = true;
                let item = self.expr(value)?;
                let elem = layout::of(self.module.program, &value.ty);
                let result = match ty {
                    Type::Result { ok, .. } => ok.as_ref(),
                    other => other,
                };
                let Type::Sync(kind, _) = result else {
                    unreachable!("checked reference-counted constructor")
                };
                let size = self.int("i64", elem.size);
                let align = self.int("i64", elem.align);
                let header = self.call("__vero_rc_new", &[size, align], PTR);
                let null = self.zero(PTR);
                let accepted = self.icmp("ne", &header, &null);
                let initialize = |this: &mut Self| {
                    this.pin_rc(*kind);
                    let payload = this.rc_payload(&header, elem.align);
                    this.store(&payload, &item);
                };
                if op == New {
                    self.require(&accepted, span, "shared allocation refused");
                    initialize(self);
                    Some(header)
                } else {
                    self.choose(
                        &accepted,
                        &self.ty(ty),
                        |this| {
                            initialize(this);
                            Some(this.sum(ty, VariantId::Ok, &[(0, header.clone())]))
                        },
                        |this| Some(this.unaccepted_item(ty, &item)),
                    )
                }
            }
            Inspect | Share | Downgrade | Upgrade => {
                self.module.sync_runtime = true;
                let Type::Sync(kind, elem) = &value.ty else {
                    unreachable!()
                };
                let header = self.expr(value)?;
                match op {
                    Inspect => {
                        Some(self.rc_payload(&header, layout::of(self.module.program, elem).align))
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

    fn atomic_operation(
        &mut self,
        op: AtomicOp,
        args: &'p [CheckedArgument],
        ty: &Type,
    ) -> Option<Value> {
        use AtomicOp::*;
        self.module.sync_runtime = true;
        let receiver = &args[0].value;
        let Type::Sync(SyncKind::Atomic, elem) = &receiver.ty else {
            unreachable!()
        };
        let ptr = self.address(receiver)?;
        let width = self.int("i8", layout::of(self.module.program, elem).size);
        let operation = self.int("i8", op as u8);
        let bits = |this: &mut Self, i: usize| {
            let value = this.expr(&args[i].value)?;
            Some(if value.ir == PTR {
                this.cast("ptrtoint", &value, "i64")
            } else if value.ir == "i64" {
                value
            } else {
                this.value(
                    "i64",
                    format!("llvm.zext {} : {} to i64", value.name, value.ir),
                )
            })
        };
        let data = if op == Load {
            self.int("i64", 0)
        } else {
            bits(self, 1usize)?
        };
        let desired = if op == CompareExchange {
            bits(self, 2usize)?
        } else {
            self.int("i64", 0)
        };
        let order_index = match op {
            Load => 1,
            CompareExchange => 3,
            _ => 2,
        };
        let order = self.expr(&args[order_index].value)?;
        let order = self.extract(&order, 0, "i32");
        let failure = if op == CompareExchange {
            let value = self.expr(&args[4].value)?;
            self.extract(&value, 0, "i32")
        } else {
            self.int("i32", 0)
        };
        let old = self.call(
            "__vero_atomic",
            &[ptr, width, operation, data.clone(), desired, order, failure],
            "i64",
        );
        if op == Store {
            return Some(self.unit());
        }
        let ir = self.ty(elem);
        let item = if ir == PTR {
            self.cast("inttoptr", &old, PTR)
        } else if ir == "i64" {
            old.clone()
        } else {
            self.value(&ir, format!("llvm.trunc {} : i64 to {ir}", old.name))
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
        let align = self.int("i64", alignment);
        self.call("__vero_rc_payload", &[header.clone(), align], PTR)
    }

    fn rc_update(&mut self, header: &Value, kind: SyncKind, op: u8) -> Value {
        let atomic = self.boolean(matches!(kind, SyncKind::Arc | SyncKind::ArcWeak));
        let op = self.int("i8", op);
        self.call("__vero_rc_update", &[header.clone(), atomic, op], "i1")
    }

    fn pin_rc(&mut self, kind: SyncKind) {
        // One pin per live worker-local handle. Moves preserve this pin;
        // borrowed places rely on the backing handle's lifetime proof.
        if matches!(kind, SyncKind::Shared | SyncKind::Weak) {
            self.scheduler_pin();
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
        self.module.sync_runtime = true;
        let header = self.load(ptr, PTR);
        let done = self.label();
        if matches!(kind, SyncKind::Shared | SyncKind::Arc) {
            let last = self.rc_update(&header, kind, 3);
            let destroy = self.label();
            self.conditional(&last, destroy, done);
            self.begin(destroy);
            let alignment = layout::of(self.module.program, elem).align;
            let payload = self.rc_payload(&header, alignment);
            self.drop_ptr(&payload, elem);
            // Keep the implicit weak reference through destruction. A weak
            // handle released by the payload cannot free this block early.
        }
        let last = self.rc_update(&header, kind, 4);
        let free = self.label();
        self.conditional(&last, free, done);
        self.begin(free);
        let elem = layout::of(self.module.program, elem);
        let size = self.int("i64", elem.size);
        let align = self.int("i64", elem.align);
        self.call("__vero_rc_free", &[header, size, align], UNIT);
        self.jump(done);
        self.begin(done);
        if matches!(kind, SyncKind::Shared | SyncKind::Weak) {
            self.scheduler_unpin();
        }
    }
}
