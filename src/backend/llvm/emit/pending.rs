use super::*;
use crate::mir::PendingExitId;

impl FnEmitter<'_, '_> {
    pub(super) fn receipt(&mut self, bb: usize, id: PendingExitId, value: &LlvmVal) -> LlvmVal {
        let spec = &self.body.semantics.pending_specs[id];
        if spec.needs_tag() {
            self.func.extractvalue(bb, value, 1, LlvmType::I32)
        } else if !spec.needs_receipt() {
            LlvmVal::int(32, 0)
        } else if spec.singleton_payload().is_some() {
            self.func.extractvalue(bb, value, 0, LlvmType::I32)
        } else {
            value.clone()
        }
    }

    pub(super) fn with_receipt(
        &mut self,
        bb: usize,
        id: PendingExitId,
        value: &LlvmVal,
        receipt: &LlvmVal,
    ) -> LlvmVal {
        let spec = &self.body.semantics.pending_specs[id];
        if spec.needs_tag() {
            self.func.insertvalue(bb, value, receipt, 1)
        } else if !spec.needs_receipt() {
            value.clone()
        } else if spec.singleton_payload().is_some() {
            self.func.insertvalue(bb, value, receipt, 0)
        } else {
            receipt.clone()
        }
    }

    pub(super) fn pack(
        &mut self,
        bb: usize,
        id: PendingExitId,
        route: u32,
        receipt: &LlvmVal,
        payload: Option<LlvmVal>,
    ) -> LlvmVal {
        let tables = &self.body.semantics;
        let spec = &tables.pending_specs[id];
        let ty = pending_exit_layout(self.module.program, tables, spec).ty;
        let zero = LlvmVal::zero(ty.clone());
        if !spec.needs_tag() {
            if !spec.needs_receipt() {
                return payload.unwrap_or(zero);
            }
            let value = self.with_receipt(bb, id, &zero, receipt);
            return match payload {
                Some(p) if p.ty.has_abi_slot() => self.func.insertvalue(bb, &value, &p, 1),
                _ => value,
            };
        }
        let tagged = self
            .func
            .insertvalue(bb, &zero, &LlvmVal::int(32, route.into()), 0);
        let value = self.with_receipt(bb, id, &tagged, receipt);
        if let Some(p) = payload
            && let Some(mt) = &spec.routes[route as usize].payload_ty
            && mir_ty_layout(self.module.program, tables, mt).size > 0
        {
            let slot = self.func.alloca(&ty);
            self.func.store(bb, &value, &slot);
            let addr = self.func.gep_struct_field(bb, &ty, &slot, 2);
            self.func.store(bb, &p, &addr);
            self.func.load(bb, &slot, ty)
        } else {
            value
        }
    }

    pub(super) fn payload(
        &mut self,
        bb: usize,
        id: PendingExitId,
        route: u32,
        value: &LlvmVal,
    ) -> Option<LlvmVal> {
        let tables = &self.body.semantics;
        let spec = &tables.pending_specs[id];
        let mt = spec.routes[route as usize].payload_ty.as_ref()?;
        let layout = mir_ty_layout(self.module.program, tables, mt);
        let ty = layout.ty;
        Some(if layout.size == 0 {
            LlvmVal::zero(ty)
        } else if spec.needs_tag() {
            let slot = self.func.alloca(&value.ty);
            self.func.store(bb, value, &slot);
            let addr = self.func.gep_struct_field(bb, &value.ty, &slot, 2);
            self.func.load(bb, &addr, ty)
        } else if spec.needs_receipt() {
            self.func.extractvalue(bb, value, 1, ty)
        } else {
            value.clone()
        })
    }

    pub(super) fn forward(
        &mut self,
        cur: &mut usize,
        value: LlvmVal,
        from: PendingExitId,
        to: PendingExitId,
        routes: &[(u32, u32)],
    ) -> LlvmVal {
        if from == to && routes.iter().all(|(a, b)| a == b) {
            return value;
        }
        let receipt = self.receipt(*cur, from, &value);
        if !self.body.semantics.pending_specs[from].needs_tag() {
            let payload = self.payload(*cur, from, 0, &value);
            return self.pack(*cur, to, routes[0].1, &receipt, payload);
        }
        let tag = self.func.extractvalue(*cur, &value, 0, LlvmType::I32);
        let join = self.func.add_fresh_block("forward_join");
        let label = self.func.blocks[join].label.clone();
        let tables = &self.body.semantics;
        let ty = pending_exit_layout(self.module.program, tables, &tables.pending_specs[to]).ty;
        let mut incoming = Vec::new();
        let mut cases = Vec::new();
        for &(src, dst) in routes {
            let bb = self.func.add_fresh_block("forward");
            let pred = self.func.blocks[bb].label.clone();
            cases.push((src, pred.clone()));
            let payload = self.payload(bb, from, src, &value);
            let mapped = self.pack(bb, to, dst, &receipt, payload);
            incoming.push((mapped.repr, pred));
            self.func.br(bb, &label);
        }
        self.checked_switch(*cur, &tag, &cases);
        *cur = join;
        if !ty.has_abi_slot() {
            return LlvmVal::zero(ty);
        }
        let result = self.func.fresh("mapped");
        self.func.blocks[join].phis.push(LlvmPhi {
            result: result.clone(),
            ty: ty.clone(),
            incoming,
        });
        LlvmVal::local(ty, result)
    }
}
