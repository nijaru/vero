//! Lower the checked registrar, cleanup context, and task environment to the
//! scheduler ABI. The cleanup ledger decides what closes on each edge.

use super::{ExprId, FnId, Function, LocalId, Module, Type, UNIT, Value, VariantId, layout};
use crate::checked::{CheckedBlock, CheckedExpr};

const PTR: &str = "!llvm.ptr";
pub(super) const RUNTIME: &str = r#"  llvm.func @__vero_scope_enter(i64) -> !llvm.ptr
  llvm.func @__vero_scope_drain(!llvm.ptr)
  llvm.func @__vero_scope_cancel(!llvm.ptr)
  llvm.func @__vero_scope_request_cancel(!llvm.ptr)
  llvm.func @__vero_scope_requested_cancel(!llvm.ptr) -> i1
  llvm.func @__vero_scope_is_cancelled(!llvm.ptr) -> i1
  llvm.func @__vero_cleanup_enter(i64) -> !llvm.ptr
  llvm.func @__vero_cleanup_exit(!llvm.ptr)
  llvm.func @__vero_scope_spawn(!llvm.ptr, !llvm.ptr, i64, !llvm.ptr, !llvm.ptr, i64, !llvm.ptr) -> !llvm.ptr
  llvm.func @__vero_task_join(!llvm.ptr, !llvm.ptr)
  llvm.func @__vero_task_drop(!llvm.ptr)
"#;
pub(super) const AFFINITY_RUNTIME: &str = r#"  llvm.func @__vero_sched_pin()
  llvm.func @__vero_sched_unpin()
"#;

impl Module<'_> {
    fn task_entry(&mut self, env_ty: &Type, direct: FnId, result_ty: &Type) -> String {
        let key = (direct, env_ty.clone());
        if let Some(id) = self.task_entries.get(&key) {
            return format!("vero_task_entry_{id}");
        }
        let id = self.task_entries.len();
        self.task_entries.insert(key, id);
        let symbol = format!("vero_task_entry_{id}");
        debug_assert_eq!(self.program.functions[direct.0].call_type(), *result_ty);
        let result_size = layout::of(self.program, result_ty).size;
        let mut thunk = Function::new(self, Type::Void);
        let env = Value {
            name: "%env".into(),
            ir: PTR.into(),
        };
        let out = Value {
            name: "%out".into(),
            ir: PTR.into(),
        };
        let args = thunk.closure_operands(&env, env_ty, direct);
        let result = thunk.call_fn(direct, &args, &thunk.ty(result_ty));
        if let Some(result) = thunk.call_result(result, result_ty) {
            thunk.drop_remaining_captures(&env, env_ty, direct);
            if result_size != 0 {
                thunk.store(&out, &result);
            }
            let unit = thunk.unit();
            thunk.ret(&unit);
        }
        thunk.finish_abi(
            &format!("internal @{symbol}"),
            "%env: !llvm.ptr, %out: !llvm.ptr",
        );
        symbol
    }
}

impl<'p> Function<'_, 'p> {
    pub(super) fn scope_body(
        &mut self,
        id: ExprId,
        registrar: Option<LocalId>,
        deadline: Option<&'p CheckedExpr>,
        body: &'p CheckedBlock,
    ) -> Option<Value> {
        let deadline = if let Some(deadline) = deadline {
            let instant = self.expr(deadline)?;
            self.extract(&instant, 0, "i64")
        } else {
            debug_assert!(registrar.is_some(), "checked cleanup needs a deadline");
            self.int("i64", u64::MAX)
        };
        self.module.scope_runtime = true;
        if let Some(local) = registrar {
            let native = self.call("__vero_scope_enter", &[deadline], PTR);
            self.store(&self.frame.locals[local.0].clone(), &native);
        } else {
            let native = self.call("__vero_cleanup_enter", &[deadline], PTR);
            let slot = self.cancel_context_slot(id);
            self.store(&slot, &native);
        }
        // The normal ledger saves the tail through lexical cleanup. Transfer
        // edges instead run their own ledger, which also closes the context.
        self.block(body)
    }

    fn cancel_context_slot(&mut self, id: ExprId) -> Value {
        if let Some(slot) = self.frame.cancel_contexts.get(&id) {
            return slot.clone();
        }
        let slot = self.slot(PTR);
        self.frame.cancel_contexts.insert(id, slot.clone());
        slot
    }

    pub(super) fn end_cancel_context(&mut self, id: ExprId) {
        let slot = self.frame.cancel_contexts[&id].clone();
        let native = self.load(&slot, PTR);
        self.call("__vero_cleanup_exit", &[native], UNIT);
    }

    pub(super) fn cancel_scope(&mut self, registrar: LocalId) {
        let scope = self.load(&self.frame.locals[registrar.0].clone(), PTR);
        self.call("__vero_scope_cancel", &[scope], UNIT);
    }

    pub(super) fn drain_scope(&mut self, registrar: LocalId) {
        let scope = self.load(&self.frame.locals[registrar.0].clone(), PTR);
        self.call("__vero_scope_drain", &[scope], UNIT);
    }

    pub(super) fn scope_query(&mut self, receiver: &'p CheckedExpr, query: bool) -> Option<Value> {
        // A normal Read argument passes the address of the Scope slot; expr
        // gets the value stored in it, which is the scheduler's registrar.
        let scope = self.expr(receiver)?;
        self.module.scope_runtime = true;
        Some(if query {
            self.call("__vero_scope_is_cancelled", &[scope], "i1")
        } else {
            self.call("__vero_scope_request_cancel", &[scope], UNIT)
        })
    }

    pub(super) fn spawn(
        &mut self,
        registrar: &'p CheckedExpr,
        task: &'p CheckedExpr,
        direct: FnId,
        ty: &Type,
    ) -> Option<Value> {
        let Type::Result { ok, err } = ty else {
            unreachable!("checked spawn result")
        };
        let Type::TaskHandle(result) = ok.as_ref() else {
            unreachable!("checked spawn handle")
        };
        let (refusal, recover) = match err.as_ref() {
            Type::Tuple(fields) => (&fields[0], true),
            error => (error, false),
        };
        let Type::Enum(refused, _) = refusal else {
            unreachable!("checked SpawnError enum")
        };
        self.module.scope_runtime = true;
        let scope = self.expr(registrar)?;
        let env = self.expr(task)?;
        let env = self.spill(&env);
        let env_size = self.int("i64", layout::of(self.module.program, &task.ty).size);
        let result_size = self.int("i64", layout::of(self.module.program, result).size);
        // Every admitted task runs to completion. Its entry owns the live
        // captures and drops any the once body did not consume. The runtime
        // calls env_drop *after* entry, so it must not drop the tuple again.
        let env_drop = self.zero(PTR);
        let result_drop = self.drop_address(result);
        let symbol = self.module.task_entry(&task.ty, direct, result);
        let entry = self.callback_address(&symbol);
        let handle = self.call(
            "__vero_scope_spawn",
            &[
                scope,
                env.clone(),
                env_size,
                env_drop,
                entry,
                result_size,
                result_drop,
            ],
            PTR,
        );
        let null = self.zero(PTR);
        let admitted = self.icmp("ne", &handle, &null);
        self.choose(
            &admitted,
            &self.ty(ty),
            |this| Some(this.sum(ty, VariantId::Ok, &[(0, handle)])),
            |this| {
                // The runtime takes the prepared environment only on success.
                let error = this.sum(refusal, VariantId::Enum(*refused, 0), &[]);
                let error = if recover {
                    // Protect the first field for Err. Ordinary captures
                    // still drop in reverse preparation order.
                    let Type::Tuple(fields) = &task.ty else {
                        unreachable!()
                    };
                    let ptr = this.field_ptr(&env, &task.ty, 0);
                    let item = this.load(&ptr, &this.ty(&fields[0]));
                    for index in (1..fields.len()).rev() {
                        this.drop_field(&env, &task.ty, index);
                    }
                    let pair = this.zero(&this.ty(err));
                    let pair = this.insert(&pair, 0, &error);
                    this.insert(&pair, 1, &item)
                } else {
                    this.drop_ptr(&env, &task.ty);
                    error
                };
                Some(this.sum(ty, VariantId::Err, &[(0, error)]))
            },
        )
    }

    fn callback_address(&mut self, symbol: &str) -> Value {
        self.value(PTR, format_args!("llvm.mlir.addressof @{symbol} : {PTR}"))
    }

    pub(super) fn drop_address(&mut self, ty: &Type) -> Value {
        if let Some(id) = self.module.drop_id(ty) {
            let sym = self.module.drop_symbol(id);
            self.callback_address(&sym)
        } else {
            self.zero(PTR)
        }
    }

    pub(super) fn task_join(&mut self, receiver: &'p CheckedExpr, ty: &Type) -> Option<Value> {
        self.module.scope_runtime = true;
        let task = self.expr(receiver)?;
        let ir = self.ty(ty);
        let empty = layout::of(self.module.program, ty).size == 0;
        let out = if empty {
            self.zero(PTR)
        } else {
            self.slot(&ir)
        };
        self.call("__vero_task_join", &[task, out.clone()], UNIT);
        let value = if empty {
            self.zero(&ir)
        } else {
            self.load(&out, &ir)
        };
        self.call_result(value, ty)
    }

    pub(super) fn drop_task(&mut self, ptr: &Value) {
        self.module.scope_runtime = true;
        let task = self.load(ptr, PTR);
        self.call("__vero_task_drop", &[task], UNIT);
    }

    pub(super) fn scheduler_pin(&mut self) {
        self.module.affinity_runtime = true;
        self.call("__vero_sched_pin", &[], UNIT);
    }

    pub(super) fn scheduler_unpin(&mut self) {
        self.module.affinity_runtime = true;
        self.call("__vero_sched_unpin", &[], UNIT);
    }
}
