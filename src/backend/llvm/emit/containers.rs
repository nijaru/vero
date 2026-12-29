//! Allocation and recovery shared by owned containers.
use super::*;
use crate::checked::{ArenaOp, BoxOp};

impl FnEmitter<'_, '_> {
    pub(super) fn runtime_call(
        &mut self,
        bb: usize,
        name: &str,
        args: &[LlvmVal],
        ret: LlvmType,
    ) -> LlvmVal {
        self.module.llvm.declare(
            name,
            ret.clone(),
            args.iter().map(|v| v.ty.clone()).collect(),
            "",
        );
        self.func.call(bb, &format!("@{name}"), args, ret)
    }
    pub(super) fn refused(&mut self, bb: usize, ret: &Type, item: Option<&LlvmVal>) -> LlvmVal {
        let Type::Result { err, .. } = ret else {
            unreachable!()
        };
        // AllocationError.Refused is the first (zero-tagged) variant.
        let mut payload = LlvmVal::zero(layout_of(self.module.program, err).ty);
        if let Some(item) = item
            && item.ty.has_abi_slot()
        {
            payload = self.func.insertvalue(bb, &payload, item, 1);
        }
        self.emit_sum(bb, ret, VariantId::Err, &[payload])
    }
    fn accept_item(
        &mut self,
        cur: &mut usize,
        ret: &Type,
        item: &LlvmVal,
        ptr: LlvmVal,
    ) -> LlvmVal {
        let valid = self.func.icmp(*cur, "ne", &ptr, &LlvmVal::null_ptr());
        let no = self.refused(*cur, ret, Some(item));
        self.when(cur, &valid, no, |this, bb| {
            this.func.store(*bb, item, &ptr);
            this.emit_sum(*bb, ret, VariantId::Ok, &[ptr])
        })
    }
    pub(super) fn box_op(
        &mut self,
        cur: &mut usize,
        op: BoxOp,
        id: ValueId,
        ret: &Type,
    ) -> LlvmVal {
        let item = self.operand(*cur, id);
        match op {
            BoxOp::Inspect => item,
            BoxOp::IntoInner => {
                let storage = layout_of(self.module.program, ret);
                let v = if storage.size == 0 {
                    LlvmVal::zero(storage.ty)
                } else {
                    self.func.load(*cur, &item, storage.ty)
                };
                self.module.free_box(&mut self.func, *cur, &item, ret);
                v
            }
            BoxOp::NewRecover => {
                let storage = layout_of(self.module.program, self.argument_ty(id));
                if storage.size == 0 {
                    self.module.llvm.box_sentinels.insert(storage.align);
                    let ptr = LlvmVal::global_sym(format!("box_zst_{}", storage.align));
                    return self.emit_sum(*cur, ret, VariantId::Ok, &[ptr]);
                }
                let ptr = self.runtime_call(
                    *cur,
                    "__vero_alloc_zeroed",
                    &[
                        LlvmVal::int(64, storage.size.into()),
                        LlvmVal::int(64, storage.align.into()),
                    ],
                    LlvmType::Ptr,
                );
                self.accept_item(cur, ret, &item, ptr)
            }
        }
    }
    pub(super) fn arena_op(
        &mut self,
        cur: &mut usize,
        op: ArenaOp,
        args: &[crate::mir::CallArg],
        ret: &Type,
        span: Span,
    ) -> Option<LlvmVal> {
        let a = self.operand(*cur, args[0].value);
        if op == ArenaOp::New {
            let valid = self.func.icmp(*cur, "sge", &a, &LlvmVal::int(64, 0));
            self.emit_require(cur, &valid, span, "negative arena capacity");
            let ptr = self.runtime_call(*cur, "__vero_arena_new", &[a], LlvmType::Ptr);
            let valid = self.func.icmp(*cur, "ne", &ptr, &LlvmVal::null_ptr());
            let arena = self.func.insertvalue(
                *cur,
                &LlvmVal::zero(layout_of(self.module.program, &Type::Arena).ty),
                &ptr,
                0,
            );
            let yes = self.emit_sum(*cur, ret, VariantId::Ok, &[arena]);
            let no = self.refused(*cur, ret, None);
            return Some(self.func.select(*cur, &valid, &yes, &no));
        }
        let header = self.func.extractvalue(*cur, &a, 0, LlvmType::Ptr);
        if op == ArenaOp::Reset {
            self.runtime_call(*cur, "__vero_arena_reset", &[header], LlvmType::Void);
            return None;
        }
        let item = self.operand(*cur, args[1].value);
        let storage = layout_of(self.module.program, self.argument_ty(args[1].value));
        let ptr = self.runtime_call(
            *cur,
            "__vero_arena_alloc",
            &[
                header,
                LlvmVal::int(64, storage.size.into()),
                LlvmVal::int(64, storage.align.into()),
            ],
            LlvmType::Ptr,
        );
        Some(self.accept_item(cur, ret, &item, ptr))
    }
}
