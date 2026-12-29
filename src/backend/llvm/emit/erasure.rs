//! Fat values pair a payload address with a table of drop and dispatch thunks.
use super::super::layout::indirect_input;
use super::*;
use crate::checked::{CallableMode, ParamIntent};
use crate::lower::VtableEntry;
use crate::mir::ErasureKind;

pub(super) fn slot(
    f: &mut LlvmFunction,
    bb: usize,
    fat: &LlvmVal,
    index: usize,
) -> (LlvmVal, LlvmVal) {
    let data = f.extractvalue(bb, fat, 0, LlvmType::Ptr);
    let table = f.extractvalue(bb, fat, 1, LlvmType::Ptr);
    let address = f.gep_elem(bb, &LlvmType::Ptr, &table, &LlvmVal::int(64, index as i128));
    (data, f.load(bb, &address, LlvmType::Ptr))
}
fn thunk(name: &str, ret: LlvmType) -> LlvmFunction {
    let mut f = LlvmFunction::new(
        "internal ",
        name,
        ret,
        vec![LlvmParam {
            name: "%data".into(),
            ty: LlvmType::Ptr,
            noalias: false,
        }],
    );
    f.add_block("entry");
    f
}
fn parameter(f: &mut LlvmFunction, ty: LlvmType) -> LlvmVal {
    let name = format!("%arg{}", f.params.len());
    f.params.push(LlvmParam {
        name: name.clone(),
        ty: ty.clone(),
        noalias: false,
    });
    LlvmVal::local(ty, name)
}
impl ModuleEmitter<'_> {
    pub(super) fn free_box(
        &mut self,
        f: &mut LlvmFunction,
        bb: usize,
        data: &LlvmVal,
        elem: &Type,
    ) {
        let storage = layout_of(self.program, elem);
        if storage.size != 0 {
            self.llvm.declare(
                "__vero_dealloc",
                LlvmType::Void,
                vec![LlvmType::Ptr, LlvmType::I64, LlvmType::I64],
                "",
            );
            f.call(
                bb,
                "@__vero_dealloc",
                &[
                    data.clone(),
                    LlvmVal::int(64, storage.size.into()),
                    LlvmVal::int(64, storage.align.into()),
                ],
                LlvmType::Void,
            );
        }
    }
    pub(super) fn emit_vtables(&mut self) -> Result<()> {
        let program = self.program;
        let data = LlvmVal::local(LlvmType::Ptr, "%data");
        for (index, table) in self.native.vtables.iter().enumerate() {
            let name = format!("vero_vtable_{index}");
            let payload = &table.payload;
            let storage = layout_of(program, payload);
            let mut symbols = vec![format!("{name}_drop")];
            let mut drop = thunk(&symbols[0], LlvmType::Void);
            self.drop_ptr(&mut drop, 0, &data, payload)?;
            self.free_box(&mut drop, 0, &data, payload);
            drop.ret(0, None);
            self.llvm.push_function(drop);
            for (i, entry) in table.methods.iter().enumerate() {
                let symbol = format!("{name}_method_{i}");
                let result = match entry {
                    VtableEntry::Method(_, t) => t,
                    VtableEntry::Invoke { signature, .. } => &signature.result,
                };
                let ret = layout_of(program, result).ty;
                let mut f = thunk(&symbol, ret.clone());
                let value = match entry {
                    VtableEntry::Method(id, _) => {
                        let callee = &program.functions[id.0];
                        let receiver = &callee.params[0];
                        let recv = if indirect(receiver) {
                            data.clone()
                        } else if storage.size == 0 {
                            LlvmVal::zero(storage.ty.clone())
                        } else {
                            f.load(0, &data, storage.ty.clone())
                        };
                        if receiver.intent == ParamIntent::Take {
                            self.free_box(&mut f, 0, &data, payload);
                        }
                        let mut operands = vec![recv];
                        operands.extend(
                            callee.params[1..]
                                .iter()
                                .map(|p| parameter(&mut f, param_abi_ty(program, p))),
                        );
                        let actual = callee.call_type();
                        let v = f.call(
                            0,
                            &self.symbol(id.0),
                            &operands,
                            layout_of(program, &actual).ty,
                        );
                        if actual != *result && ret.has_abi_slot() {
                            let tmp = f.alloca(&v.ty);
                            f.store(0, &v, &tmp);
                            let p =
                                payload_ptr(program, &mut f, 0, &tmp, &actual, VariantId::Ok, 0);
                            f.load(0, &p, ret)
                        } else if actual != *result {
                            LlvmVal::zero(ret)
                        } else {
                            v
                        }
                    }
                    VtableEntry::Invoke { direct, signature } => {
                        let (target, mut operands) = if let Some(id) = direct {
                            (
                                self.symbol(id.0),
                                self.closure_operands(&mut f, 0, &data, payload, *id)?,
                            )
                        } else {
                            let value = f.load(0, &data, storage.ty.clone());
                            if payload.is_erased_box() {
                                let (ptr, target) = slot(&mut f, 0, &value, 1);
                                (target.repr, vec![ptr])
                            } else {
                                (value.repr, vec![])
                            }
                        };
                        for (intent, t) in &signature.params {
                            let ty = if indirect_input(*intent, t) {
                                LlvmType::Ptr
                            } else {
                                layout_of(program, t).ty
                            };
                            operands.push(parameter(&mut f, ty));
                        }
                        let value = f.call(0, &target, &operands, ret);
                        if signature.mode == CallableMode::Once {
                            if let Some(id) = direct {
                                self.remaining_captures(&mut f, 0, &data, payload, *id)?;
                            } else if payload
                                .boxed_callable()
                                .is_some_and(|s| s.mode != CallableMode::Once)
                            {
                                self.drop_ptr(&mut f, 0, &data, payload)?;
                            }
                            self.free_box(&mut f, 0, &data, payload);
                        }
                        value
                    }
                };
                if *result == Type::Never {
                    f.unreachable(0)
                } else {
                    f.ret(0, Some(&value))
                }
                self.llvm.push_function(f);
                symbols.push(symbol);
            }
            self.llvm.pointer_tables.insert(name, symbols);
        }
        Ok(())
    }
}
impl FnEmitter<'_, '_> {
    pub(super) fn erase(
        &mut self,
        bb: usize,
        kind: &ErasureKind,
        plan: &CallPlan<Type>,
    ) -> Result<LlvmVal> {
        let id = plan.args[0].value;
        let index = match kind {
            ErasureKind::Reborrow => return Ok(self.operand(bb, id)),
            ErasureKind::Concrete(_) | ErasureKind::Callable(_) => {
                return Err(Diagnostic::invalid("V0900", "unspecialized erasure"));
            }
            ErasureKind::Native(i) => *i,
        };
        if self.module.glue_unit.is_some() {
            self.module
                .llvm
                .external_tables
                .insert(index, self.module.native.vtables[index].methods.len() + 1);
        }
        let data = if plan.return_ty.is_erased_box() {
            self.operand(bb, id)
        } else if let Some((p, _)) = self.acquired.get(&id) {
            p.clone()
        } else {
            self.prepare_arg(bb, id, true)
        };
        let fat = LlvmVal::zero(layout_of(self.module.program, &plan.return_ty).ty);
        let fat = self.func.insertvalue(bb, &fat, &data, 0);
        Ok(self.func.insertvalue(
            bb,
            &fat,
            &LlvmVal::global_sym(format!("vero_vtable_{index}")),
            1,
        ))
    }
    pub(super) fn dyn_method(
        &mut self,
        bb: usize,
        plan: &CallPlan<Type>,
        index: usize,
        params: &[(ParamIntent, Type)],
        strip: bool,
    ) -> LlvmVal {
        let mut args = plan.args.iter().collect::<Vec<_>>();
        args.sort_by_key(|a| a.parameter);
        let fat = self.operand(bb, args[0].value);
        let (data, target) = slot(&mut self.func, bb, &fat, index);
        let mut argv = vec![data];
        for a in &args[1..] {
            let (intent, ty) = &params[a.parameter];
            argv.push(self.prepare_arg(bb, a.value, indirect_input(*intent, ty)));
        }
        let ret = match &plan.return_ty {
            Type::Result { ok, err } if strip && **err == Type::Never => ok.as_ref(),
            t => t,
        };
        let value = self.func.call(
            bb,
            &target.repr,
            &argv,
            layout_of(self.module.program, ret).ty,
        );
        if ret != &plan.return_ty {
            self.emit_sum(bb, &plan.return_ty, VariantId::Ok, &[value])
        } else {
            value
        }
    }
}
