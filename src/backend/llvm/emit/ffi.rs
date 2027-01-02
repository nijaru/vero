//! Hosted C ABI. Clang classifies aggregates and narrow scalars, while the
//! generated bridges exchange only addresses with the direct LLVM module.
mod source;
use super::*;
use crate::checked::{CallableAbi, CallableSignature, CheckedFunction, CheckedParam, RawOp};
pub(in crate::backend) use source::direct_c;
use source::{CSource, arguments};
use std::{collections::BTreeSet, fmt::Write};

#[derive(Default)]
pub(super) struct Foreign {
    calls: BTreeSet<FnId>,
    addresses: BTreeSet<FnId>,
    indirect: BTreeMap<CallableSignature, usize>,
    source: CSource,
}

impl ModuleEmitter<'_> {
    fn declare_c(&mut self, f: &CheckedFunction) {
        let params = f
            .params
            .iter()
            .map(|p| layout_of(self.program, &p.ty).ty)
            .collect();
        let ret = if f.return_ty == Type::Void {
            LlvmType::Void
        } else {
            layout_of(self.program, &f.return_ty).ty
        };
        self.llvm.declare(f.name.clone(), ret, params, "");
    }

    pub(super) fn export_c(&mut self, id: FnId) {
        let f = &self.program.functions[id.0];
        let outputs = usize::from(f.return_ty != Type::Void);
        let arity = outputs + f.params.len();
        let body = format!("__vero_c_body_{}", id.0);
        let arg = |i: usize| LlvmVal::local(LlvmType::Ptr, format!("%arg{i}"));
        let params = (0..arity)
            .map(|i| LlvmParam {
                name: arg(i).repr,
                ty: LlvmType::Ptr,
                noalias: false,
            })
            .collect();
        let mut func = self.llvm.function("", &body, LlvmType::Void, params);
        let bb = func.add_block("entry");
        let args = f
            .params
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let ptr = arg(i + outputs);
                if indirect(p) {
                    ptr
                } else {
                    func.load(bb, &ptr, layout_of(self.program, &p.ty).ty)
                }
            })
            .collect::<Vec<_>>();
        let result = func.call(
            bb,
            &self.symbol(id.0),
            &args,
            layout_of(self.program, &f.return_ty).ty,
        );
        if outputs != 0 {
            func.store(bb, &result, &arg(0));
        }
        func.ret(bb, None);
        self.llvm.push_function(func);
        self.ffi
            .source
            .export(self.program, f, &body, outputs, arity);
    }
}

impl FnEmitter<'_, '_> {
    pub(super) fn function_address(&mut self, bb: usize, id: FnId) -> LlvmVal {
        let f = &self.module.program.functions[id.0];
        if f.boundary.abi() != CallableAbi::C {
            return LlvmVal::local(LlvmType::Ptr, self.module.symbol(id.0));
        }
        if direct_c(&f.params, &f.return_ty) {
            self.module.declare_c(f);
            return LlvmVal::global_sym(&f.name);
        }
        let bridge = format!("__vero_c_address_{}", id.0);
        if self.module.ffi.addresses.insert(id) {
            let c = &mut self.module.ffi.source;
            let (params, result) = c.function_types(self.module.program, f);
            let target = c.symbol(&f.name, &params, &result);
            writeln!(c.code,"typedef {result} (*{bridge}_fn)({});\n{bridge}_fn {bridge}(void) {{ return &{target}; }}",arguments(params.len(),|i|params[i].clone())).unwrap();
            self.module
                .llvm
                .declare(bridge.clone(), LlvmType::Ptr, vec![], "");
        }
        self.func
            .call(bb, &format!("@{bridge}"), &[], LlvmType::Ptr)
    }

    pub(super) fn import_c(&mut self, bb: usize, id: FnId, plan: &CallPlan<Type>) -> LlvmVal {
        let f = &self.module.program.functions[id.0];
        if direct_c(&f.params, &f.return_ty) {
            self.module.declare_c(f);
            let args = self.operands(bb, &plan.args);
            return self.func.call(
                bb,
                &format!("@{}", f.name),
                &args,
                layout_of(self.module.program, &f.return_ty).ty,
            );
        }
        let symbol = format!("__vero_c_call_{}", id.0);
        if self.module.ffi.calls.insert(id) {
            let c = &mut self.module.ffi.source;
            let (params, result) = c.function_types(self.module.program, f);
            let target = c.symbol(&f.name, &params, &result);
            c.call_bridge(&symbol, &target, &params, &result, None);
        }
        self.bridge(bb, &symbol, None, plan)
    }

    pub(super) fn indirect_c(
        &mut self,
        bb: usize,
        pointer: LlvmVal,
        sig: &CallableSignature,
        plan: &CallPlan<Type>,
    ) -> LlvmVal {
        let ffi = &mut self.module.ffi;
        let idx = ffi.indirect.len();
        let symbol = format!(
            "__vero_c_invoke_{}",
            ffi.indirect.get(sig).copied().unwrap_or(idx)
        );
        if let std::collections::btree_map::Entry::Vacant(entry) = ffi.indirect.entry(sig.clone()) {
            entry.insert(idx);
            let c = &mut ffi.source;
            let program = self.module.program;
            let ptr = c.ty(program, &Type::FnPointer(Box::new(sig.clone())));
            let params = sig
                .params
                .iter()
                .map(|(_, t)| c.ty(program, t))
                .collect::<Vec<_>>();
            let result = c.ty(program, &sig.result);
            c.call_bridge(&symbol, "target", &params, &result, Some(&ptr));
        }
        self.bridge(bb, &symbol, Some(pointer), plan)
    }

    fn bridge(
        &mut self,
        bb: usize,
        symbol: &str,
        pointer: Option<LlvmVal>,
        plan: &CallPlan<Type>,
    ) -> LlvmVal {
        let ret = layout_of(self.module.program, &plan.return_ty).ty;
        let slot = ret.has_abi_slot().then(|| self.func.alloca(&ret));
        let mut args = plan.args.iter().collect::<Vec<_>>();
        args.sort_by_key(|a| a.parameter);
        let operands = pointer
            .into_iter()
            .chain(slot.iter().cloned())
            .chain(
                args.into_iter()
                    .map(|a| self.prepare_arg(bb, a.value, true)),
            )
            .collect::<Vec<_>>();
        self.module.llvm.declare(
            symbol,
            LlvmType::Void,
            vec![LlvmType::Ptr; operands.len()],
            "",
        );
        let unit = self
            .func
            .call(bb, &format!("@{symbol}"), &operands, LlvmType::Void);
        slot.map_or(unit, |ptr| self.func.load(bb, &ptr, ret))
    }

    pub(super) fn raw(
        &mut self,
        bb: usize,
        op: &RawOp,
        args: &[crate::mir::CallArg],
        ret: &Type,
    ) -> Option<LlvmVal> {
        use RawOp::*;
        if *op == Null {
            return Some(LlvmVal::null_ptr());
        }
        let values = self.operands(bb, args);
        let ptr = &values[0];
        let ty = layout_of(self.module.program, ret).ty;
        Some(match op {
            Null => unreachable!(),
            FromRawParts | FromStaticRawParts => {
                let i = usize::from(*op == FromRawParts);
                let view = self.func.insertvalue(bb, &LlvmVal::zero(ty), &values[i], 0);
                self.func.insertvalue(bb, &view, &values[i + 1], 1)
            }
            IsNull => self.func.icmp(bb, "eq", ptr, &LlvmVal::null_ptr()),
            Cast => ptr.clone(),
            SpanAddress => self.func.extractvalue(bb, ptr, 0, LlvmType::Ptr),
            Read => self.func.load(bb, ptr, ty),
            ReadVolatile => {
                let name = self.func.fresh("volatile");
                self.func
                    .emit_raw(bb, format!("{name} = load volatile {ty}, ptr {}", ptr.repr));
                LlvmVal::local(ty, name)
            }
            WriteVolatile => {
                let v = &values[1];
                self.func.emit_raw(
                    bb,
                    format!("store volatile {} {}, ptr {}", v.ty, v.repr, ptr.repr),
                );
                return None;
            }
            WriteInit | WriteReplace => {
                let old = (*op == WriteReplace).then(|| self.func.load(bb, ptr, ty));
                self.func.store(bb, &values[1], ptr);
                return old;
            }
            Offset(elem) => self.func.gep_elem(
                bb,
                &layout_of(self.module.program, elem).ty,
                ptr,
                &values[1],
            ),
        })
    }
}
