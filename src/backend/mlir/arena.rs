use super::{Function, Span, Type, UNIT, Value, VariantId, layout};
use crate::checked::{ArenaOp, CheckedArgument};

const PTR: &str = "!llvm.ptr";

impl<'p> Function<'_, 'p> {
    pub(super) fn arena_operation(
        &mut self,
        op: ArenaOp,
        args: &'p [CheckedArgument],
        ty: &Type,
        span: Span,
    ) -> Option<Value> {
        use ArenaOp::*;
        self.module.arena_runtime = true;
        if op == New {
            let cap = self.expr(&args[0].value)?;
            let zero = self.int("i64", 0);
            let valid = self.icmp("sge", &cap, &zero);
            self.require(&valid, span, "negative arena capacity");
            let header = self.call("__vero_arena_new", &[cap], PTR);
            let null = self.zero(PTR);
            let accepted = self.icmp("ne", &header, &null);
            return self.allocated_owner(&accepted, ty, |this| {
                let arena = this.zero(layout::ARENA);
                this.insert(&arena, 0, &header)
            });
        }
        let arena = self.expr(&args[0].value)?;
        let header = self.extract(&arena, 0, PTR);
        if op == Reset {
            return Some(self.call("__vero_arena_reset", &[header], UNIT));
        }
        let item = self.expr(&args[1].value)?;
        let payload = layout::of(self.module.program, &args[1].value.ty);
        let size = self.int("i64", payload.size);
        let align = self.int("i64", payload.align);
        let ptr = self.call("__vero_arena_alloc", &[header, size, align], PTR);
        let null = self.zero(PTR);
        let accepted = self.icmp("ne", &ptr, &null);
        self.choose(
            &accepted,
            &self.ty(ty),
            |this| {
                this.store(&ptr, &item);
                Some(this.sum(ty, VariantId::Ok, &[(0, ptr)]))
            },
            |this| Some(this.unaccepted_item(ty, &item)),
        )
    }

    pub(super) fn drop_arena(&mut self, ptr: &Value) {
        self.module.arena_runtime = true;
        let arena = self.load(ptr, layout::ARENA);
        let header = self.extract(&arena, 0, PTR);
        self.call("__vero_arena_free", &[header], UNIT);
    }

    pub(super) fn drop_arena_value(&mut self, ptr: &Value, elem: &Type) {
        let payload = self.load(ptr, PTR);
        self.drop_ptr(&payload, elem);
    }

    pub(super) fn allocated_owner(
        &mut self,
        accepted: &Value,
        ty: &Type,
        build: impl FnOnce(&mut Self) -> Value,
    ) -> Option<Value> {
        let Type::Result { err, .. } = ty else {
            unreachable!()
        };
        self.choose(
            accepted,
            &self.ty(ty),
            |this| {
                let owner = build(this);
                Some(this.sum(ty, VariantId::Ok, &[(0, owner)]))
            },
            |this| {
                let refused = layout::variants(this.module.program, err)[0];
                let error = this.sum(err, refused, &[]);
                Some(this.sum(ty, VariantId::Err, &[(0, error)]))
            },
        )
    }

    /// Commit only after capacity or scratch has been secured. The checked
    /// return type distinguishes a trapping operation from its try_ form.
    pub(super) fn on_allocation(
        &mut self,
        accepted: &Value,
        ty: &Type,
        span: Span,
        trap: &str,
        commit: impl FnOnce(&mut Self),
    ) -> Option<Value> {
        if *ty == Type::Void {
            self.require(accepted, span, trap);
            commit(self);
            return Some(self.unit());
        }
        let Type::Result { err, .. } = ty else {
            unreachable!()
        };
        self.choose(
            accepted,
            &self.ty(ty),
            |this| {
                commit(this);
                Some(this.sum(ty, VariantId::Ok, &[]))
            },
            |this| {
                let refused = layout::variants(this.module.program, err)[0];
                let error = this.sum(err, refused, &[]);
                Some(this.sum(ty, VariantId::Err, &[(0, error)]))
            },
        )
    }

    pub(super) fn unaccepted_item(&mut self, ty: &Type, item: &Value) -> Value {
        let Type::Result { err, .. } = ty else {
            unreachable!("fallible allocation")
        };
        let error_ty = layout::field(self.module.program, err, 0);
        let refused = layout::variants(self.module.program, error_ty)[0];
        let error = self.sum(error_ty, refused, &[]);
        let tuple = self.zero(&self.ty(err));
        let tuple = self.insert(&tuple, 0, &error);
        let tuple = self.insert(&tuple, 1, item);
        self.sum(ty, VariantId::Err, &[(0, tuple)])
    }
}
