//! Host MIR -> Typed Direct LLVM 23 IR emitter (Stage 1 vertical slice).
//!
//! Consumes verified `HostBody<Type, Specialized>` plus `NativeProgram`
//! native side tables (`drop_hooks`, `debug_hooks`), emitting clean LLVM 23 IR
//! directly without MLIR.

mod debug;
mod drop;
mod pending;

use super::ir::{LlvmFunction, LlvmModule, LlvmParam, LlvmPhi, LlvmType, LlvmVal};
use super::layout::{
    indirect, layout_of, mir_ty_layout, param_abi_ty, pending_exit_layout, variant_fields,
    variant_tag,
};
use crate::checked::Acquisition;
use crate::checked::gpu::{GpuOp, GpuType};
use crate::checked::{
    BinaryOp, BuiltinOp, CheckedProgram, Exit, FnId, IoErrorTag, IoOp, TextOp, Type, UnaryOp,
    VariantId,
};
use crate::diag::{Diagnostic, Result, SourceMap, Span};
use crate::lower::NativeProgram;
use crate::mir::verify::Dominators;
use crate::mir::{
    AggregateKind, BlockId, Body, CallPlan, Edge, HostBody, Idx, InstKind, LocalId, LocalKind,
    MirBuiltinOp, MirCallTarget, MirConstantValue, MirModule, MirTy, ObligationOp, PendingRoute,
    PlaceId, PlaceProjection, Specialized, Terminator, ValueId, ValueProjection, host_legalize,
};
use std::collections::BTreeMap;

pub enum Entry<'a> {
    Executable(FnId),
    Tests(&'a [usize]),
}

pub fn emit_module(
    native: &NativeProgram,
    mir: &MirModule<Type, Specialized>,
    sources: &SourceMap,
    entry: Entry<'_>,
    triple: &str,
    data_layout: &str,
) -> Result<LlvmModule> {
    let program = &native.checked;
    let test_entry = matches!(entry, Entry::Tests(_));
    let mut ctx = ModuleEmitter {
        program,
        native,
        sources,
        test_entry,
        llvm: LlvmModule::new(triple, data_layout),
        task_entries: BTreeMap::new(),
        glues: BTreeMap::new(),
    };

    for (&fn_id, structured_body) in &mir.functions {
        if program.gpu.device_functions.contains(&fn_id) {
            continue;
        }
        let host_body = host_legalize(structured_body.clone());
        let name = format!("vero_fn_{}", fn_id.0);
        ctx.emit_function(&name, "internal ", &host_body, Some(fn_id))?;
    }

    match entry {
        Entry::Executable(entry_id) => {
            ctx.emit_main(entry_id)?;
        }
        Entry::Tests(tests) => {
            for &idx in tests {
                let structured_body = &mir.tests[&idx];
                let host_body = host_legalize(structured_body.clone());
                let name = format!("vero_test_{idx}");
                ctx.emit_function(&name, "internal ", &host_body, None)?;
            }
            ctx.emit_test_harness(tests);
        }
    }

    Ok(ctx.llvm)
}

struct ModuleEmitter<'a> {
    program: &'a CheckedProgram,
    native: &'a NativeProgram,
    sources: &'a SourceMap,
    test_entry: bool,
    llvm: LlvmModule,
    task_entries: BTreeMap<(FnId, Type), String>,
    glues: BTreeMap<Type, Option<String>>,
}

impl<'a> ModuleEmitter<'a> {
    fn init_entry(&mut self, f: &mut LlvmFunction, bb: usize) {
        self.llvm
            .declare("__vero_io_init", LlvmType::Void, vec![], "");
        f.call(bb, "@__vero_io_init", &[], LlvmType::Void);
        if self.llvm.consumes_argv() {
            self.llvm.declare(
                "__vero_env_init",
                LlvmType::Void,
                vec![LlvmType::I32, LlvmType::Ptr],
                "",
            );
            f.call(
                bb,
                "@__vero_env_init",
                &[
                    LlvmVal::local(LlvmType::I32, "%argc"),
                    LlvmVal::local(LlvmType::Ptr, "%argv"),
                ],
                LlvmType::Void,
            );
        }
    }

    fn emit_main(&mut self, entry_id: FnId) -> Result<()> {
        let func = &self.program.functions[entry_id.0];
        let ret_ty = layout_of(self.program, &func.call_type()).ty;
        let mut f = LlvmFunction::new(
            "",
            "main",
            LlvmType::I32,
            vec![
                LlvmParam {
                    name: "%argc".into(),
                    ty: LlvmType::I32,
                    noalias: false,
                },
                LlvmParam {
                    name: "%argv".into(),
                    ty: LlvmType::Ptr,
                    noalias: false,
                },
            ],
        );
        let mut bb = f.add_block("entry");
        self.init_entry(&mut f, bb);
        let call_res = f.call(bb, &format!("@vero_fn_{}", entry_id.0), &[], ret_ty);
        let exit_code = if let Some(err) = &func.result_header_err {
            let tag = f.extractvalue(bb, &call_res, 0, LlvmType::I32);
            let is_ok = f.icmp(bb, "eq", &tag, &LlvmVal::int(32, 0));
            let slot = f.alloca(&call_res.ty);
            f.store(bb, &call_res, &slot);
            f.cond_br(bb, &is_ok, "success", "error");
            let failure = f.add_block("error");
            let ty = func.call_type();
            let ptr = payload_ptr(self.program, &mut f, failure, &slot, &ty, VariantId::Err, 0);
            let end = self.render_error(&mut f, failure, &ptr, err, true)?;
            f.ret(end, Some(&LlvmVal::int(32, 1)));
            bb = f.add_block("success");
            if matches!(&ty, Type::Result { ok, .. } if matches!(**ok, Type::I32 | Type::U32)) {
                let ptr = payload_ptr(self.program, &mut f, bb, &slot, &ty, VariantId::Ok, 0);
                f.load(bb, &ptr, LlvmType::I32)
            } else {
                LlvmVal::int(32, 0)
            }
        } else if matches!(func.call_type(), Type::I32 | Type::U32) {
            call_res
        } else {
            LlvmVal::int(32, 0)
        };
        let final_code = if self.llvm.uses("__vero_report_") {
            self.llvm
                .declare("__vero_report_status", LlvmType::I32, vec![], "");
            let status = f.call(bb, "@__vero_report_status", &[], LlvmType::I32);
            let is_zero = f.icmp(bb, "eq", &exit_code, &LlvmVal::int(32, 0));
            f.select(bb, &is_zero, &status, &exit_code)
        } else {
            exit_code
        };
        f.ret(bb, Some(&final_code));
        self.llvm.push_function(f);
        Ok(())
    }

    fn emit_test_harness(&mut self, tests: &[usize]) {
        self.llvm
            .declare("__vero_test_enable_faults", LlvmType::Void, vec![], "");
        self.llvm
            .declare("__vero_test_index", LlvmType::I64, vec![], "");
        self.llvm.declare(
            "__vero_test_confirm",
            LlvmType::Void,
            vec![LlvmType::I32, LlvmType::Ptr, LlvmType::I64],
            "",
        );

        let mut f = LlvmFunction::new(
            "",
            "main",
            LlvmType::I32,
            vec![
                LlvmParam {
                    name: "%argc".into(),
                    ty: LlvmType::I32,
                    noalias: false,
                },
                LlvmParam {
                    name: "%argv".into(),
                    ty: LlvmType::Ptr,
                    noalias: false,
                },
            ],
        );
        let entry = f.add_block("entry");
        self.init_entry(&mut f, entry);
        f.call(entry, "@__vero_test_enable_faults", &[], LlvmType::Void);
        let index = f.call(entry, "@__vero_test_index", &[], LlvmType::I64);
        let mut cur = entry;
        for (i, &test_idx) in tests.iter().enumerate() {
            let expected = LlvmVal::int(64, i as i128);
            let matches = f.icmp(cur, "eq", &index, &expected);
            let yes = f.add_block(format!("test_{i}"));
            let next = f.add_block(format!("next_{i}"));
            let yes_label = f.blocks[yes].label.clone();
            let next_label = f.blocks[next].label.clone();
            f.cond_br(cur, &matches, &yes_label, &next_label);

            let ret_ty = match &self.program.tests[test_idx].err_ty {
                Some(err) => layout_of(self.program, &Type::result(Type::Void, err.clone())).ty,
                None => LlvmType::Void,
            };
            let res = f.call(yes, &format!("@vero_test_{test_idx}"), &[], ret_ty);
            let status = if self.program.tests[test_idx].err_ty.is_some() {
                let tag = f.extractvalue(yes, &res, 0, LlvmType::I32);
                let ok = f.icmp(yes, "eq", &tag, &LlvmVal::int(32, 0));
                f.select(yes, &ok, &LlvmVal::int(32, 0), &LlvmVal::int(32, 1))
            } else {
                LlvmVal::int(32, 0)
            };
            f.call(
                yes,
                "@__vero_test_confirm",
                &[status.clone(), LlvmVal::null_ptr(), LlvmVal::int(64, 0)],
                LlvmType::Void,
            );
            f.ret(yes, Some(&status));
            cur = next;
        }
        f.ret(cur, Some(&LlvmVal::int(32, 1)));
        self.llvm.push_function(f);
    }

    fn ensure_task_entry(
        &mut self,
        env_ty: &Type,
        direct: FnId,
        result_ty: &Type,
    ) -> Result<String> {
        let key = (direct, env_ty.clone());
        if let Some(sym) = self.task_entries.get(&key) {
            return Ok(sym.clone());
        }
        let id = self.task_entries.len();
        let sym = format!("vero_task_entry_{id}");
        self.task_entries.insert(key, sym.clone());

        let result_layout = layout_of(self.program, result_ty);
        let mut thunk = LlvmFunction::new(
            "internal ",
            sym.clone(),
            LlvmType::Void,
            vec![
                LlvmParam {
                    name: "%env".into(),
                    ty: LlvmType::Ptr,
                    noalias: false,
                },
                LlvmParam {
                    name: "%out".into(),
                    ty: LlvmType::Ptr,
                    noalias: false,
                },
            ],
        );
        let bb = thunk.add_block("entry");
        let env_ptr = LlvmVal::local(LlvmType::Ptr, "%env");
        let out_ptr = LlvmVal::local(LlvmType::Ptr, "%out");

        let call_args = self.closure_operands(&mut thunk, bb, &env_ptr, env_ty, direct)?;
        let res = thunk.call(
            bb,
            &format!("@vero_fn_{}", direct.0),
            &call_args,
            result_layout.ty.clone(),
        );
        self.remaining_captures(&mut thunk, bb, &env_ptr, env_ty, direct)?;
        if result_layout.size > 0 {
            thunk.store(bb, &res, &out_ptr);
        }
        thunk.ret(bb, None);
        self.llvm.push_function(thunk);
        Ok(sym)
    }

    fn closure_operands(
        &self,
        f: &mut LlvmFunction,
        bb: usize,
        env: &LlvmVal,
        ty: &Type,
        direct: FnId,
    ) -> Result<Vec<LlvmVal>> {
        let Type::Tuple(fields) = ty else {
            return Err(Diagnostic::invalid(
                "V0900",
                "expected closure environment tuple",
            ));
        };
        let layout = layout_of(self.program, ty).ty;
        let params = &self.program.functions[direct.0].params;
        let mut args = Vec::new();
        for (i, field) in fields.iter().enumerate() {
            let param = &params[i];
            let mut addr = f.gep_struct_field(bb, &layout, env, i);
            if *field == Type::CaptureAddress {
                addr = f.load(bb, &addr, LlvmType::Ptr);
            }
            let abi = param_abi_ty(self.program, param);
            args.push(if indirect(param) {
                addr
            } else if abi.has_abi_slot() {
                f.load(bb, &addr, abi)
            } else {
                LlvmVal::zero(abi)
            });
        }
        Ok(args)
    }

    fn remaining_captures(
        &mut self,
        f: &mut LlvmFunction,
        bb: usize,
        env: &LlvmVal,
        ty: &Type,
        direct: FnId,
    ) -> Result<()> {
        let Type::Tuple(fields) = ty else {
            unreachable!()
        };
        let function = &self.program.functions[direct.0];
        for (i, field) in fields.iter().enumerate().rev() {
            let param = &function.params[i];
            if param.intent != crate::checked::ParamIntent::Take
                && !function.once_captures.contains(&param.local)
                && self.glue(field)?.is_some()
            {
                let addr = f.gep_struct_field(bb, &layout_of(self.program, ty).ty, env, i);
                self.drop_ptr(f, bb, &addr, field)?;
            }
        }
        Ok(())
    }

    fn emit_function(
        &mut self,
        symbol: &str,
        linkage: &'static str,
        host: &HostBody<Type, Specialized>,
        fn_id: Option<FnId>,
    ) -> Result<()> {
        let body = &host.0;
        let ret_ty = layout_of(self.program, &body.return_ty).ty;

        let checked_params = fn_id
            .map(|id| self.program.functions[id.0].params.as_slice())
            .unwrap_or(&[]);
        let mut llvm_params = Vec::new();
        let mut param_arg_names: BTreeMap<usize, LlvmVal> = BTreeMap::new();
        for (idx, param) in checked_params.iter().enumerate() {
            let abi = param_abi_ty(self.program, param);
            let name = format!("%arg{idx}");
            if abi.has_abi_slot() {
                llvm_params.push(LlvmParam {
                    name: name.clone(),
                    ty: abi.clone(),
                    noalias: false,
                });
                param_arg_names.insert(idx, LlvmVal::local(abi, name));
            } else {
                param_arg_names.insert(idx, LlvmVal::zero(abi));
            }
        }

        let mut func = LlvmFunction::new(linkage, symbol, ret_ty, llvm_params);
        let dom = Dominators::compute(body);

        // Pre-allocate LLVM blocks for all reachable MIR blocks.
        let mut mir_to_llvm_bb: BTreeMap<BlockId, usize> = BTreeMap::new();
        // Ensure entry block is ALWAYS LLVM block 0!
        let entry_idx = func.add_block(format!("bb{}", body.entry.0));
        mir_to_llvm_bb.insert(body.entry, entry_idx);
        for (bb_id, _) in body.blocks.iter_enumerated() {
            if bb_id != body.entry && dom.is_reachable(bb_id) {
                let idx = func.add_block(format!("bb{}", bb_id.0));
                mir_to_llvm_bb.insert(bb_id, idx);
            }
        }

        // Pre-assign SSA names and phi placeholders for every reachable block parameter.
        let mut vals: BTreeMap<ValueId, LlvmVal> = BTreeMap::new();
        let mut phi_map: BTreeMap<(BlockId, usize), usize> = BTreeMap::new();
        for (&bb_id, &llvm_bb) in &mir_to_llvm_bb {
            for (p_idx, &param_val) in body.blocks[bb_id].params.iter().enumerate() {
                let llvm_ty =
                    mir_ty_layout(self.program, &body.semantics, &body.values[param_val].ty).ty;
                if llvm_ty.has_abi_slot() {
                    let res = func.fresh("p");
                    let phi_idx = func.blocks[llvm_bb].phis.len();
                    func.blocks[llvm_bb].phis.push(LlvmPhi {
                        result: res.clone(),
                        ty: llvm_ty.clone(),
                        incoming: Vec::new(),
                    });
                    phi_map.insert((bb_id, p_idx), phi_idx);
                    vals.insert(param_val, LlvmVal::local(llvm_ty, res));
                } else {
                    vals.insert(param_val, LlvmVal::zero(llvm_ty));
                }
            }
        }

        // Allocate stack slots for locals (indirect params reuse `%arg{i}` directly!).
        let mut local_slots: Vec<LocalStorage> = Vec::with_capacity(body.locals.len());
        for (_, local) in body.locals.iter_enumerated() {
            match local.kind {
                LocalKind::Param { index, .. } => {
                    let checked_param = &checked_params[index];
                    let arg_val = param_arg_names[&index].clone();
                    if indirect(checked_param) {
                        local_slots.push(LocalStorage::DirectPtr(arg_val));
                    } else {
                        let ty = layout_of(self.program, &local.ty).ty;
                        if ty.has_abi_slot() {
                            let slot = func.alloca(&ty);
                            func.store(entry_idx, &arg_val, &slot);
                            local_slots.push(LocalStorage::Slot(slot));
                        } else {
                            local_slots.push(LocalStorage::ZeroSized);
                        }
                    }
                }
                LocalKind::ProjectionBinding { .. } => {
                    // Holds `ptr` to the yielded place.
                    let slot = func.alloca(&LlvmType::Ptr);
                    local_slots.push(LocalStorage::IndirectPtrSlot(slot));
                }
                LocalKind::GpuRegistrar { .. }
                | LocalKind::ScopeRegistrar
                | LocalKind::CancelContext { .. } => {
                    let slot = func.alloca(&LlvmType::Ptr);
                    local_slots.push(LocalStorage::Slot(slot));
                }
                LocalKind::User | LocalKind::Temp => {
                    if local.borrowed {
                        let slot = func.alloca(&LlvmType::Ptr);
                        local_slots.push(LocalStorage::IndirectPtrSlot(slot));
                    } else {
                        let ty = layout_of(self.program, &local.ty).ty;
                        if ty.has_abi_slot() {
                            let slot = func.alloca(&ty);
                            local_slots.push(LocalStorage::Slot(slot));
                        } else {
                            local_slots.push(LocalStorage::ZeroSized);
                        }
                    }
                }
            }
        }

        let mut fn_emit = FnEmitter {
            module: self,
            body,
            func,
            mir_to_llvm_bb,
            phi_map,
            vals,
            local_slots,
            leaves: BTreeMap::new(),
            acquired: BTreeMap::new(),
            address_places: BTreeMap::new(),
        };
        fn_emit.init_readiness()?;

        // Block IDs reflect allocation order, not SSA dominance. Back edges
        // can already reference their header's preassigned phi names.
        for &bb_id in dom.reverse_postorder() {
            fn_emit.emit_block(bb_id)?;
        }

        let finished = fn_emit.func;
        self.llvm.push_function(finished);
        Ok(())
    }
}

#[derive(Clone)]
enum LocalStorage {
    /// Indirect function parameter: already holds the address of the value.
    DirectPtr(LlvmVal),
    /// Entry-block `alloca` storing the local's value directly.
    Slot(LlvmVal),
    /// Entry-block `alloca ptr` storing a pointer to the borrowed/yielded place.
    IndirectPtrSlot(LlvmVal),
    ZeroSized,
}

struct FnEmitter<'m, 'a> {
    module: &'m mut ModuleEmitter<'a>,
    body: &'m Body<Type, Specialized>,
    func: LlvmFunction,
    mir_to_llvm_bb: BTreeMap<BlockId, usize>,
    phi_map: BTreeMap<(BlockId, usize), usize>,
    vals: BTreeMap<ValueId, LlvmVal>,
    local_slots: Vec<LocalStorage>,
    leaves: BTreeMap<LocalId, Vec<drop::Leaf>>,
    // Retain the evaluated place: capture formation must not recompute an index.
    acquired: BTreeMap<ValueId, (LlvmVal, Acquisition)>,
    address_places: BTreeMap<ValueId, PlaceId>,
}

impl<'m, 'a> FnEmitter<'m, 'a> {
    fn val(&self, id: ValueId) -> LlvmVal {
        self.vals.get(&id).cloned().unwrap_or_else(|| {
            let ty = mir_ty_layout(
                self.module.program,
                &self.body.semantics,
                &self.body.values[id].ty,
            )
            .ty;
            assert!(!ty.has_abi_slot(), "missing LLVM definition for {id:?}");
            LlvmVal::zero(ty)
        })
    }

    fn mir_val_ty(&self, id: ValueId) -> &Type {
        self.body.values[id]
            .ty
            .as_value()
            .expect("expected value MirTy")
    }

    fn emit_block(&mut self, bb_id: BlockId) -> Result<()> {
        let mut cur = self.mir_to_llvm_bb[&bb_id];
        let block = &self.body.blocks[bb_id];

        for inst in &block.instructions {
            let span = self.body.source.span(inst.origin);
            let res = self.emit_inst(&mut cur, &inst.kind, inst.result, span)?;
            if let (Some(res_id), Some(llvm_val)) = (inst.result, res) {
                self.vals.insert(res_id, llvm_val);
            }
        }

        self.emit_terminator(cur, &block.terminator)?;
        Ok(())
    }

    fn checked_switch(&mut self, cur: usize, tag: &LlvmVal, cases: &[(u32, String)]) {
        let invalid = self.func.add_fresh_block("invalid_tag");
        self.func.unreachable(invalid);
        self.func
            .switch_i32(cur, tag, &self.func.blocks[invalid].label.clone(), cases);
    }

    fn edge_label(&mut self, from_llvm_bb: usize, edge: &Edge) -> String {
        let mut pred_label = self.func.blocks[from_llvm_bb].label.clone();
        let target_llvm_bb = self.mir_to_llvm_bb[&edge.target];
        let target = &self.func.blocks[target_llvm_bb];
        let mut label = target.label.clone();
        if target
            .phis
            .first()
            .is_some_and(|phi| phi.incoming.iter().any(|(_, p)| p == &pred_label))
        {
            let split = self.func.add_fresh_block("edge");
            self.func.br(split, &label);
            label = self.func.blocks[split].label.clone();
            pred_label = label.clone();
        }
        for (p_idx, &arg_id) in edge.arguments.iter().enumerate() {
            if let Some(&phi_idx) = self.phi_map.get(&(edge.target, p_idx)) {
                let arg_val = self.val(arg_id);
                self.func.blocks[target_llvm_bb].phis[phi_idx]
                    .incoming
                    .push((arg_val.repr, pred_label.clone()));
            }
        }
        label
    }

    fn emit_edge_br(&mut self, from_llvm_bb: usize, edge: &Edge) {
        let target_label = self.edge_label(from_llvm_bb, edge);
        self.func.br(from_llvm_bb, &target_label);
    }

    fn emit_trap_in(&mut self, bb: usize, span: Span, message: &str) {
        self.module.trap(&mut self.func, bb, span, message);
    }
}

impl ModuleEmitter<'_> {
    fn trap(&mut self, func: &mut LlvmFunction, bb: usize, span: Span, message: &str) {
        self.llvm.declare(
            "__vero_trap",
            LlvmType::Void,
            vec![
                LlvmType::Ptr,
                LlvmType::I64,
                LlvmType::Ptr,
                LlvmType::I64,
                LlvmType::I64,
                LlvmType::I64,
            ],
            "noreturn nounwind",
        );
        let (path, line, col) = if span.file.0 == u32::MAX {
            (b"<builtin>".as_slice(), 0usize, 0usize)
        } else {
            let source = self.sources.get(span.file);
            let (line, col) = source.position(span.start);
            (source.path.as_os_str().as_encoded_bytes(), line, col)
        };
        let (file_ptr, file_len) = self.llvm.intern_bytes(path);
        let (msg_ptr, msg_len) = self.llvm.intern_bytes(message.as_bytes());
        func.call(
            bb,
            "@__vero_trap",
            &[
                msg_ptr,
                msg_len,
                file_ptr,
                file_len,
                LlvmVal::int(64, line as i128),
                LlvmVal::int(64, col as i128),
            ],
            LlvmType::Void,
        );
        func.unreachable(bb);
    }
}

impl<'m, 'a> FnEmitter<'m, 'a> {
    fn emit_require(&mut self, cur: &mut usize, valid: &LlvmVal, span: Span, message: &str) {
        let ok_bb = self.func.add_fresh_block("ok");
        let trap_bb = self.func.add_fresh_block("trap");
        let ok_label = self.func.blocks[ok_bb].label.clone();
        let trap_label = self.func.blocks[trap_bb].label.clone();
        self.func.cond_br(*cur, valid, &ok_label, &trap_label);
        self.emit_trap_in(trap_bb, span, message);
        *cur = ok_bb;
    }

    fn addr_of_place(&mut self, cur: &mut usize, place_id: PlaceId, span: Span) -> LlvmVal {
        let place = &self.body.places[place_id];
        let root_local = place.root;
        let mut ptr = match &self.local_slots[root_local.index()] {
            LocalStorage::DirectPtr(p) | LocalStorage::Slot(p) => p.clone(),
            LocalStorage::IndirectPtrSlot(slot) => {
                let slot = slot.clone();
                self.func.load(*cur, &slot, LlvmType::Ptr)
            }
            LocalStorage::ZeroSized => LlvmVal::null_ptr(),
        };
        let mut cur_ty = self.body.locals[root_local].ty.clone();
        let projs = place.projections.clone();
        for proj in projs.iter() {
            match proj {
                PlaceProjection::Field(idx) => {
                    let struct_llvm_ty = layout_of(self.module.program, &cur_ty).ty;
                    ptr = self
                        .func
                        .gep_struct_field(*cur, &struct_llvm_ty, &ptr, *idx);
                    cur_ty = field_type(self.module.program, &cur_ty, *idx);
                }
                PlaceProjection::Index {
                    index,
                    proven_in_bounds,
                } => {
                    let idx_val = self.val(*index);
                    let (data_ptr, elem_ty) = self.index_address_from_ptr(
                        cur,
                        &ptr,
                        &cur_ty,
                        &idx_val,
                        *proven_in_bounds,
                        span,
                    );
                    ptr = data_ptr;
                    cur_ty = elem_ty;
                }
                PlaceProjection::DerefBox => {
                    ptr = self.func.load(*cur, &ptr, LlvmType::Ptr);
                    if let Type::Box(inner) = cur_ty {
                        cur_ty = *inner;
                    }
                }
                PlaceProjection::DerefPlaceRef => {
                    ptr = self.func.load(*cur, &ptr, LlvmType::Ptr);
                }
                PlaceProjection::VariantPayload { variant, field } => {
                    ptr = payload_ptr(
                        self.module.program,
                        &mut self.func,
                        *cur,
                        &ptr,
                        &cur_ty,
                        *variant,
                        *field,
                    );
                    cur_ty = variant_fields(self.module.program, &cur_ty, *variant)[*field].clone();
                }
                PlaceProjection::Region(_) | PlaceProjection::Column(..) => {}
            }
        }
        ptr
    }

    fn index_address_from_ptr(
        &mut self,
        cur: &mut usize,
        base_ptr: &LlvmVal,
        base_ty: &Type,
        idx_val: &LlvmVal,
        proven_in_bounds: bool,
        span: Span,
    ) -> (LlvmVal, Type) {
        let (data_ptr, len_val, elem_ty) = match base_ty {
            Type::Array { elem, len } => (
                base_ptr.clone(),
                LlvmVal::int(64, len.array_length() as i128),
                (**elem).clone(),
            ),
            Type::Span(elem) | Type::MutSpan(elem) => {
                let view_ty = layout_of(self.module.program, base_ty).ty;
                let view = self.func.load(*cur, base_ptr, view_ty);
                let data = self.func.extractvalue(*cur, &view, 0, LlvmType::Ptr);
                let len = self.func.extractvalue(*cur, &view, 1, LlvmType::I64);
                (data, len, (**elem).clone())
            }
            Type::Str => {
                let view_ty = layout_of(self.module.program, base_ty).ty;
                let view = self.func.load(*cur, base_ptr, view_ty);
                let data = self.func.extractvalue(*cur, &view, 0, LlvmType::Ptr);
                let len = self.func.extractvalue(*cur, &view, 1, LlvmType::I64);
                (data, len, Type::U8)
            }
            Type::List(elem) => {
                let list_ty = layout_of(self.module.program, base_ty).ty;
                let list = self.func.load(*cur, base_ptr, list_ty);
                let data = self.func.extractvalue(*cur, &list, 0, LlvmType::Ptr);
                let len = self.func.extractvalue(*cur, &list, 1, LlvmType::I64);
                (data, len, (**elem).clone())
            }
            other => unreachable!("unsupported index base type in Stage 1: {other:?}"),
        };
        if !proven_in_bounds {
            // Single unsigned compare checks `0 <= idx < len` simultaneously.
            let in_bounds = self.func.icmp(*cur, "ult", idx_val, &len_val);
            self.emit_require(cur, &in_bounds, span, "index out of bounds");
        }
        let elem_llvm_ty = layout_of(self.module.program, &elem_ty).ty;
        let elem_ptr = self.func.gep_elem(*cur, &elem_llvm_ty, &data_ptr, idx_val);
        (elem_ptr, elem_ty)
    }

    fn emit_sum(
        &mut self,
        cur: usize,
        sum_ty: &Type,
        variant: VariantId,
        fields: &[LlvmVal],
    ) -> LlvmVal {
        let sum_llvm_ty = layout_of(self.module.program, sum_ty).ty;
        let slot = self.func.alloca(&sum_llvm_ty);
        let zero = LlvmVal::zero(sum_llvm_ty.clone());
        self.func.store(cur, &zero, &slot);
        let tag_ptr = self.func.gep_struct_field(cur, &sum_llvm_ty, &slot, 0);
        let tag = LlvmVal::int(32, variant_tag(variant) as i128);
        self.func.store(cur, &tag, &tag_ptr);
        if !fields.is_empty() {
            let field_tys: Vec<LlvmType> = variant_fields(self.module.program, sum_ty, variant)
                .into_iter()
                .map(|t| layout_of(self.module.program, t).ty)
                .collect();
            let payload_struct_ty = LlvmType::Struct(field_tys);
            let payload_ptr = self.func.gep_struct_field(cur, &sum_llvm_ty, &slot, 1);
            for (i, val) in fields.iter().enumerate() {
                if val.ty.has_abi_slot() {
                    let fptr = self
                        .func
                        .gep_struct_field(cur, &payload_struct_ty, &payload_ptr, i);
                    self.func.store(cur, val, &fptr);
                }
            }
        }
        self.func.load(cur, &slot, sum_llvm_ty)
    }

    fn emit_variant_field(
        &mut self,
        cur: usize,
        sum_val: &LlvmVal,
        sum_ty: &Type,
        variant: VariantId,
        field_idx: usize,
        out_ty: LlvmType,
    ) -> LlvmVal {
        if !out_ty.has_abi_slot() {
            return LlvmVal::zero(out_ty);
        }
        let sum_llvm_ty = sum_val.ty.clone();
        let slot = self.func.alloca(&sum_llvm_ty);
        self.func.store(cur, sum_val, &slot);
        let fptr = payload_ptr(
            self.module.program,
            &mut self.func,
            cur,
            &slot,
            sum_ty,
            variant,
            field_idx,
        );
        self.func.load(cur, &fptr, out_ty)
    }

    fn emit_binary(
        &mut self,
        cur: &mut usize,
        op: BinaryOp,
        operand_ty: &Type,
        lhs: &LlvmVal,
        rhs: &LlvmVal,
        span: Span,
    ) -> LlvmVal {
        if matches!(operand_ty, Type::F32 | Type::F64) {
            return match op {
                BinaryOp::Add => self.func.binop(*cur, "fadd", lhs, rhs),
                BinaryOp::Sub => self.func.binop(*cur, "fsub", lhs, rhs),
                BinaryOp::Mul => self.func.binop(*cur, "fmul", lhs, rhs),
                BinaryOp::Div => self.func.binop(*cur, "fdiv", lhs, rhs),
                BinaryOp::Rem => self.func.binop(*cur, "frem", lhs, rhs),
                BinaryOp::Eq => self.func.fcmp(*cur, "oeq", lhs, rhs),
                BinaryOp::Ne => self.func.fcmp(*cur, "une", lhs, rhs),
                BinaryOp::Lt => self.func.fcmp(*cur, "olt", lhs, rhs),
                BinaryOp::Le => self.func.fcmp(*cur, "ole", lhs, rhs),
                BinaryOp::Gt => self.func.fcmp(*cur, "ogt", lhs, rhs),
                BinaryOp::Ge => self.func.fcmp(*cur, "oge", lhs, rhs),
                _ => unreachable!("invalid float binary op {op:?}"),
            };
        }
        if matches!(operand_ty, Type::Str) && matches!(op, BinaryOp::Eq | BinaryOp::Ne) {
            self.module.llvm.declare(
                "__vero_compare_bytes",
                LlvmType::I32,
                vec![LlvmType::Ptr, LlvmType::I64, LlvmType::Ptr, LlvmType::I64],
                "",
            );
            let lp = self.func.extractvalue(*cur, lhs, 0, LlvmType::Ptr);
            let ll = self.func.extractvalue(*cur, lhs, 1, LlvmType::I64);
            let rp = self.func.extractvalue(*cur, rhs, 0, LlvmType::Ptr);
            let rl = self.func.extractvalue(*cur, rhs, 1, LlvmType::I64);
            let cmp = self.func.call(
                *cur,
                "@__vero_compare_bytes",
                &[lp, ll, rp, rl],
                LlvmType::I32,
            );
            let pred = if op == BinaryOp::Eq { "eq" } else { "ne" };
            return self.func.icmp(*cur, pred, &cmp, &LlvmVal::int(32, 0));
        }

        let signed = operand_ty
            .integer_layout()
            .is_some_and(|(signed, _)| signed);
        let bits = match &lhs.ty {
            LlvmType::Int(b) => *b,
            _ => 64,
        };
        match op {
            BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul => {
                let prefix = match (op, signed) {
                    (BinaryOp::Add, true) => "sadd",
                    (BinaryOp::Add, false) => "uadd",
                    (BinaryOp::Sub, true) => "ssub",
                    (BinaryOp::Sub, false) => "usub",
                    (BinaryOp::Mul, true) => "smul",
                    (BinaryOp::Mul, false) => "umul",
                    _ => unreachable!(),
                };
                let intr = format!("llvm.{prefix}.with.overflow.i{bits}");
                let pair_ty = LlvmType::Struct(vec![lhs.ty.clone(), LlvmType::I1]);
                self.module.llvm.declare(
                    intr.clone(),
                    pair_ty.clone(),
                    vec![lhs.ty.clone(), lhs.ty.clone()],
                    "",
                );
                let pair = self.func.call(
                    *cur,
                    &format!("@{intr}"),
                    &[lhs.clone(), rhs.clone()],
                    pair_ty,
                );
                let val = self.func.extractvalue(*cur, &pair, 0, lhs.ty.clone());
                let ovf = self.func.extractvalue(*cur, &pair, 1, LlvmType::I1);
                let ok = self.func.binop(*cur, "xor", &ovf, &LlvmVal::bool(true));
                self.emit_require(cur, &ok, span, "integer overflow");
                val
            }
            BinaryOp::Div | BinaryOp::Rem => {
                let zero = LlvmVal::int(bits, 0);
                let nz = self.func.icmp(*cur, "ne", rhs, &zero);
                self.emit_require(cur, &nz, span, "division by zero");
                if signed {
                    let min_val = LlvmVal::int(bits, -(1i128 << (bits - 1)));
                    let neg_one = LlvmVal::int(bits, -1);
                    let is_min = self.func.icmp(*cur, "eq", lhs, &min_val);
                    let is_neg1 = self.func.icmp(*cur, "eq", rhs, &neg_one);
                    let ovf = self.func.binop(*cur, "and", &is_min, &is_neg1);
                    if op == BinaryOp::Rem {
                        let divisor = self.func.select(*cur, &ovf, &LlvmVal::int(bits, 1), rhs);
                        return self.func.binop(*cur, "srem", lhs, &divisor);
                    }
                    let ok = self.func.binop(*cur, "xor", &ovf, &LlvmVal::bool(true));
                    self.emit_require(cur, &ok, span, "integer division overflow");
                }
                let mnemonic = match (op, signed) {
                    (BinaryOp::Div, true) => "sdiv",
                    (BinaryOp::Div, false) => "udiv",
                    (BinaryOp::Rem, true) => "srem",
                    (BinaryOp::Rem, false) => "urem",
                    _ => unreachable!(),
                };
                self.func.binop(*cur, mnemonic, lhs, rhs)
            }
            BinaryOp::Shl | BinaryOp::Shr => {
                let valid = self
                    .func
                    .icmp(*cur, "ult", rhs, &LlvmVal::int(bits, bits.into()));
                self.emit_require(cur, &valid, span, "shift count out of bounds");
                let right = if signed { "ashr" } else { "lshr" };
                if op == BinaryOp::Shr {
                    return self.func.binop(*cur, right, lhs, rhs);
                }
                let shifted = self.func.binop(*cur, "shl", lhs, rhs);
                let restored = self.func.binop(*cur, right, &shifted, rhs);
                let valid = self.func.icmp(*cur, "eq", &restored, lhs);
                self.emit_require(cur, &valid, span, "left shift overflow");
                shifted
            }
            BinaryOp::BitAnd | BinaryOp::And => self.func.binop(*cur, "and", lhs, rhs),
            BinaryOp::BitOr | BinaryOp::Or => self.func.binop(*cur, "or", lhs, rhs),
            BinaryOp::BitXor => self.func.binop(*cur, "xor", lhs, rhs),
            BinaryOp::Eq => self.func.icmp(*cur, "eq", lhs, rhs),
            BinaryOp::Ne => self.func.icmp(*cur, "ne", lhs, rhs),
            BinaryOp::Lt => self
                .func
                .icmp(*cur, if signed { "slt" } else { "ult" }, lhs, rhs),
            BinaryOp::Le => self
                .func
                .icmp(*cur, if signed { "sle" } else { "ule" }, lhs, rhs),
            BinaryOp::Gt => self
                .func
                .icmp(*cur, if signed { "sgt" } else { "ugt" }, lhs, rhs),
            BinaryOp::Ge => self
                .func
                .icmp(*cur, if signed { "sge" } else { "uge" }, lhs, rhs),
        }
    }

    fn emit_inst(
        &mut self,
        cur: &mut usize,
        kind: &InstKind,
        result: Option<ValueId>,
        span: Span,
    ) -> Result<Option<LlvmVal>> {
        match kind {
            InstKind::Constant(cid) => {
                let c = &self.body.semantics.constants[*cid];
                let ty = layout_of(self.module.program, &c.ty).ty;
                let val = match &c.value {
                    MirConstantValue::FunctionAddress(id) => {
                        LlvmVal::global_sym(format!("vero_fn_{}", id.0))
                    }
                    MirConstantValue::Unit => LlvmVal::zero(ty),
                    MirConstantValue::Bool(b) => LlvmVal::bool(*b),
                    MirConstantValue::Int(n) => match ty {
                        LlvmType::Int(bits) => LlvmVal::int(bits, *n),
                        LlvmType::Ptr => LlvmVal::null_ptr(),
                        _ => LlvmVal::zero(ty),
                    },
                    MirConstantValue::FloatBits { bits, is_f32 } => {
                        if *is_f32 {
                            LlvmVal::float_f32(f32::from_bits(*bits as u32))
                        } else {
                            LlvmVal::float_f64(f64::from_bits(*bits))
                        }
                    }
                    MirConstantValue::Symbolic(_) => unreachable!("unspecialized constant"),
                    MirConstantValue::Str(s) => {
                        let (ptr, len) = self.module.llvm.intern_bytes(s.as_bytes());
                        let v0 = LlvmVal::undef(ty);
                        let v1 = self.func.insertvalue(*cur, &v0, &ptr, 0);
                        self.func.insertvalue(*cur, &v1, &len, 1)
                    }
                    MirConstantValue::Bytes(bytes) => {
                        let (ptr, len) = self.module.llvm.intern_bytes(bytes);
                        let v0 = LlvmVal::undef(ty);
                        let v1 = self.func.insertvalue(*cur, &v0, &ptr, 0);
                        self.func.insertvalue(*cur, &v1, &len, 1)
                    }
                    MirConstantValue::NullPtr => LlvmVal::null_ptr(),
                };
                Ok(Some(val))
            }
            InstKind::Unary(op, operand) => {
                let v = self.val(*operand);
                let operand_ty = self.mir_val_ty(*operand).clone();
                let out = match op {
                    UnaryOp::Negate => {
                        if matches!(operand_ty, Type::F32 | Type::F64) {
                            let res = self.func.fresh("fneg");
                            self.func
                                .emit_raw(*cur, format!("{res} = fneg {} {}", v.ty, v.repr));
                            LlvmVal::local(v.ty, res)
                        } else {
                            let bits = match v.ty {
                                LlvmType::Int(b) => b,
                                _ => 64,
                            };
                            let zero = LlvmVal::int(bits, 0);
                            self.emit_binary(cur, BinaryOp::Sub, &operand_ty, &zero, &v, span)
                        }
                    }
                    UnaryOp::Not => self.func.binop(*cur, "xor", &v, &LlvmVal::bool(true)),
                    UnaryOp::BitNot => {
                        let bits = match v.ty {
                            LlvmType::Int(b) => b,
                            _ => 64,
                        };
                        self.func.binop(*cur, "xor", &v, &LlvmVal::int(bits, -1))
                    }
                };
                Ok(Some(out))
            }
            InstKind::Binary(op, l, r) => {
                let lv = self.val(*l);
                let rv = self.val(*r);
                let op_ty = self.mir_val_ty(*l).clone();
                Ok(Some(self.emit_binary(cur, *op, &op_ty, &lv, &rv, span)))
            }
            InstKind::Aggregate(kind, elems) => {
                let res_id = result.expect("Aggregate defines a result");
                let res_ty = self.mir_val_ty(res_id).clone();
                let llvm_ty = layout_of(self.module.program, &res_ty).ty;
                let vals: Vec<LlvmVal> = elems.iter().map(|v| self.val(*v)).collect();
                let out = match kind {
                    AggregateKind::Variant(var) => self.emit_sum(*cur, &res_ty, *var, &vals),
                    AggregateKind::Repeat(count) => {
                        let mut agg = LlvmVal::undef(llvm_ty);
                        let item = &vals[0];
                        for i in 0..(*count as usize) {
                            agg = self.func.insertvalue(*cur, &agg, item, i);
                        }
                        agg
                    }
                    AggregateKind::Tuple
                    | AggregateKind::Array
                    | AggregateKind::Record(_)
                    | AggregateKind::Range { .. } => {
                        if !llvm_ty.has_abi_slot() {
                            LlvmVal::zero(llvm_ty)
                        } else {
                            let mut agg = LlvmVal::undef(llvm_ty);
                            for (i, v) in vals.iter().enumerate() {
                                if v.ty.has_abi_slot() {
                                    agg = self.func.insertvalue(*cur, &agg, v, i);
                                }
                            }
                            agg
                        }
                    }
                };
                Ok(Some(out))
            }
            InstKind::Project { base, projection } => {
                let base_val = self.val(*base);
                let res_id = result.expect("Project defines a result");
                let res_ty = layout_of(self.module.program, self.mir_val_ty(res_id)).ty;
                let idx = match projection {
                    ValueProjection::Field(i) | ValueProjection::TupleIndex(i) => *i,
                    ValueProjection::RangeStart => 0,
                    ValueProjection::RangeEnd => 1,
                    ValueProjection::RangeInclusive => 2,
                    ValueProjection::RangeOpen => 3,
                };
                if !res_ty.has_abi_slot() {
                    Ok(Some(LlvmVal::zero(res_ty)))
                } else {
                    Ok(Some(self.func.extractvalue(*cur, &base_val, idx, res_ty)))
                }
            }
            InstKind::PresentAddress { address, .. } => Ok(Some(self.val(*address))),
            InstKind::AddressOf(place_id) => {
                self.address_places
                    .insert(result.expect("address result"), *place_id);
                let ptr = self.addr_of_place(cur, *place_id, span);
                Ok(Some(ptr))
            }
            InstKind::Acquire(access_id) => {
                let place_id = self.body.semantics.accesses[*access_id].place;
                let res_id = result.expect("Acquire defines a result");
                let res_ty = layout_of(self.module.program, self.mir_val_ty(res_id)).ty;
                let ptr = self.addr_of_place(cur, place_id, span);
                let acquisition = self.body.semantics.accesses[*access_id].acquisition;
                self.acquired.insert(res_id, (ptr.clone(), acquisition));
                if acquisition == Acquisition::Move {
                    self.move_out(*cur, place_id)?;
                }
                if !res_ty.has_abi_slot() {
                    return Ok(Some(LlvmVal::zero(res_ty)));
                }
                Ok(Some(self.func.load(*cur, &ptr, res_ty)))
            }
            InstKind::Store(store_id) => {
                let plan = self.body.semantics.stores[*store_id].clone();
                let rhs = self.val(plan.value);
                let (place_ty, ptr) = match plan.target {
                    crate::mir::StoreTarget::Address(v) => {
                        let MirTy::PlaceRef(ty) = &self.body.values[v].ty else {
                            unreachable!()
                        };
                        (ty.clone(), self.val(v))
                    }
                    crate::mir::StoreTarget::Place(id) => {
                        let place = &self.body.places[id];
                        let root = place.root;
                        // Initializing a ProjectionBinding or borrowed local with a PlaceRef stores the ptr itself.
                        if place.projections.is_empty()
                            && matches!(self.body.values[plan.value].ty, MirTy::PlaceRef(_))
                            && let LocalStorage::IndirectPtrSlot(slot) =
                                &self.local_slots[root.index()]
                        {
                            let slot = slot.clone();
                            self.func.store(*cur, &rhs, &slot);
                            return Ok(None);
                        }
                        let place_ty = place.ty.clone();
                        (place_ty, self.addr_of_place(cur, id, span))
                    }
                };
                if let Some(op) = plan.op {
                    let prev_ty = layout_of(self.module.program, &place_ty).ty;
                    let prev = self.func.load(*cur, &ptr, prev_ty);
                    let value = self.emit_binary(cur, op, &place_ty, &prev, &rhs, span);
                    self.func.store(*cur, &value, &ptr);
                } else {
                    self.store_owned(cur, &plan, &ptr, &place_ty, &rhs)?;
                }
                Ok(None)
            }
            InstKind::LoadIndex {
                base,
                index,
                proven_in_bounds,
            } => {
                let base_ptr = self.addr_of_place(cur, *base, span);
                let base_ty = self.body.places[*base].ty.clone();
                let idx_val = self.val(*index);
                let (elem_ptr, elem_ty) = self.index_address_from_ptr(
                    cur,
                    &base_ptr,
                    &base_ty,
                    &idx_val,
                    *proven_in_bounds,
                    span,
                );
                let elem_llvm_ty = layout_of(self.module.program, &elem_ty).ty;
                Ok(Some(self.func.load(*cur, &elem_ptr, elem_llvm_ty)))
            }
            InstKind::StoreIndex {
                base,
                index,
                value,
                proven_in_bounds,
            } => {
                let base_ptr = self.addr_of_place(cur, *base, span);
                let base_ty = self.body.places[*base].ty.clone();
                let idx_val = self.val(*index);
                let val = self.val(*value);
                let (elem_ptr, elem_ty) = self.index_address_from_ptr(
                    cur,
                    &base_ptr,
                    &base_ty,
                    &idx_val,
                    *proven_in_bounds,
                    span,
                );
                self.module
                    .drop_ptr(&mut self.func, *cur, &elem_ptr, &elem_ty)?;
                self.func.store(*cur, &val, &elem_ptr);
                Ok(None)
            }
            InstKind::MakeSpan { place, .. } => {
                let ptr = self.addr_of_place(cur, *place, span);
                let base_ty = self.body.places[*place].ty.clone();
                let view_ty = LlvmType::Struct(vec![LlvmType::Ptr, LlvmType::I64]);
                let (data, len) = match base_ty {
                    Type::Array { len, .. } => (ptr, LlvmVal::int(64, len.array_length() as i128)),
                    Type::List(_) => {
                        let list_ty = layout_of(self.module.program, &base_ty).ty;
                        let list = self.func.load(*cur, &ptr, list_ty);
                        (
                            self.func.extractvalue(*cur, &list, 0, LlvmType::Ptr),
                            self.func.extractvalue(*cur, &list, 1, LlvmType::I64),
                        )
                    }
                    _ => (ptr, LlvmVal::int(64, 0)),
                };
                let v0 = LlvmVal::undef(view_ty);
                let v1 = self.func.insertvalue(*cur, &v0, &data, 0);
                Ok(Some(self.func.insertvalue(*cur, &v1, &len, 1)))
            }
            InstKind::MakeEnvironment(env_id) => {
                let plan = self.body.semantics.environments[*env_id].clone();
                let env_llvm_ty = layout_of(self.module.program, &plan.env_ty).ty;
                if !env_llvm_ty.has_abi_slot() {
                    return Ok(Some(LlvmVal::zero(env_llvm_ty)));
                }
                let mut agg = LlvmVal::undef(env_llvm_ty);
                for (i, cap) in plan.captures.iter().enumerate() {
                    let v = if matches!(cap.acquisition, Acquisition::Read | Acquisition::Mut) {
                        if matches!(self.body.values[cap.value].ty, MirTy::PlaceRef(_)) {
                            self.val(cap.value)
                        } else {
                            self.acquired
                                .get(&cap.value)
                                .ok_or_else(|| {
                                    Diagnostic::invalid(
                                        "V0900",
                                        "borrowed capture requires an address",
                                    )
                                })?
                                .0
                                .clone()
                        }
                    } else if let Some(&place) = self.address_places.get(&cap.value) {
                        // A mutable parameter can operate on a moved-in capture.
                        // Its environment stores the owner, not its old address.
                        if cap.acquisition == Acquisition::Move {
                            self.move_out(*cur, place)?;
                        }
                        let ty = layout_of(self.module.program, &self.body.places[place].ty).ty;
                        if !ty.has_abi_slot() {
                            continue;
                        }
                        self.func.load(*cur, &self.val(cap.value), ty)
                    } else {
                        self.val(cap.value)
                    };
                    if v.ty.has_abi_slot() {
                        agg = self.func.insertvalue(*cur, &agg, &v, i);
                    }
                }
                Ok(Some(agg))
            }
            InstKind::Call(call_id) => {
                let plan = self.body.semantics.calls[*call_id].clone();
                self.emit_call(cur, &plan, span)
            }
            InstKind::Spawn {
                registrar,
                task_env,
                direct,
            } => {
                let res_id = result.expect("Spawn defines Result");
                let res_ty = self.mir_val_ty(res_id).clone();
                let out = self.emit_spawn(cur, *registrar, *task_env, *direct, &res_ty)?;
                Ok(Some(out))
            }
            InstKind::JoinTask(handle_id) => {
                let handle = self.val(*handle_id);
                let res_id = result.expect("JoinTask defines result");
                let res_ty = layout_of(self.module.program, self.mir_val_ty(res_id)).ty;
                self.module.llvm.declare(
                    "__vero_task_join",
                    LlvmType::Void,
                    vec![LlvmType::Ptr, LlvmType::Ptr],
                    "",
                );
                if res_ty.has_abi_slot() {
                    let out_slot = self.func.alloca(&res_ty);
                    self.func.call(
                        *cur,
                        "@__vero_task_join",
                        &[handle, out_slot.clone()],
                        LlvmType::Void,
                    );
                    Ok(Some(self.func.load(*cur, &out_slot, res_ty)))
                } else {
                    self.func.call(
                        *cur,
                        "@__vero_task_join",
                        &[handle, LlvmVal::null_ptr()],
                        LlvmType::Void,
                    );
                    Ok(Some(LlvmVal::zero(res_ty)))
                }
            }
            InstKind::IsVariant { value, variant } => {
                let v = self.val(*value);
                let tag = self.func.extractvalue(*cur, &v, 0, LlvmType::I32);
                let expected = LlvmVal::int(32, variant_tag(*variant) as i128);
                Ok(Some(self.func.icmp(*cur, "eq", &tag, &expected)))
            }
            InstKind::VariantField {
                value,
                variant,
                field,
            } => {
                let v = self.val(*value);
                let sum_ty = self.mir_val_ty(*value).clone();
                let res_id = result.expect("VariantField defines result");
                let out_ty = layout_of(self.module.program, self.mir_val_ty(res_id)).ty;
                Ok(Some(self.emit_variant_field(
                    *cur, &v, &sum_ty, *variant, *field, out_ty,
                )))
            }
            InstKind::BeginExit {
                site,
                spec,
                route_index,
                payload,
            } => {
                let exit = self.body.semantics.exit_sites[*site].exit;
                let receipt = if self.module.test_entry && exit == Exit::Fail {
                    1
                } else {
                    0
                };
                Ok(Some(self.pack(
                    *cur,
                    *spec,
                    *route_index,
                    &LlvmVal::int(32, receipt),
                    payload.map(|id| self.val(id)),
                )))
            }
            InstKind::PrepareCrossing { pending, scope } => {
                let pval = self.val(*pending);
                if !self.module.test_entry || !pval.ty.has_abi_slot() {
                    return Ok(Some(pval));
                }
                let MirTy::PendingExit(spec_id) = self.body.values[*pending].ty else {
                    unreachable!("verified PendingExit")
                };
                let spec = &self.body.semantics.pending_specs[spec_id];
                if !spec.needs_receipt() {
                    return Ok(Some(pval));
                }
                self.module.llvm.declare(
                    "__vero_scope_requested_cancel",
                    LlvmType::I1,
                    vec![LlvmType::Ptr],
                    "",
                );
                let scope_ptr = self.load_local_ptr(*cur, *scope);
                let was_cancelled = self.func.call(
                    *cur,
                    "@__vero_scope_requested_cancel",
                    &[scope_ptr],
                    LlvmType::I1,
                );
                let tag = spec
                    .needs_tag()
                    .then(|| self.func.extractvalue(*cur, &pval, 0, LlvmType::I32));
                let old_rcpt = self.receipt(*cur, spec_id, &pval);
                // Only Return / ReturnOk routes convert pre-existing cancellation to receipt 2.
                let mut is_return = LlvmVal::bool(false);
                for (i, r) in spec.routes.iter().enumerate() {
                    if matches!(r.route, PendingRoute::Exit(Exit::Return | Exit::ReturnOk)) {
                        let Some(tag) = &tag else {
                            is_return = LlvmVal::bool(true);
                            break;
                        };
                        let eq = self
                            .func
                            .icmp(*cur, "eq", tag, &LlvmVal::int(32, i as i128));
                        is_return = self.func.binop(*cur, "or", &is_return, &eq);
                    }
                }
                let cond = self.func.binop(*cur, "and", &was_cancelled, &is_return);
                let new_rcpt = self
                    .func
                    .select(*cur, &cond, &LlvmVal::int(32, 2), &old_rcpt);
                Ok(Some(self.with_receipt(*cur, spec_id, &pval, &new_rcpt)))
            }
            InstKind::ExtractPendingPayload {
                pending,
                spec,
                route_index,
            } => {
                let pval = self.val(*pending);
                Ok(self.payload(*cur, *spec, *route_index, &pval))
            }
            InstKind::ForwardPending {
                pending,
                from_spec,
                to_spec,
                route_map,
            } => Ok(Some(self.forward(
                cur,
                self.val(*pending),
                *from_spec,
                *to_spec,
                route_map,
            ))),
            InstKind::Effect(op) => {
                self.emit_obligation(cur, op)?;
                Ok(None)
            }
            InstKind::Device(_) => Ok(None),
        }
    }

    fn load_local_ptr(&mut self, cur: usize, local: LocalId) -> LlvmVal {
        match &self.local_slots[local.index()] {
            LocalStorage::Slot(slot) => {
                let slot = slot.clone();
                self.func.load(cur, &slot, LlvmType::Ptr)
            }
            LocalStorage::DirectPtr(p) => p.clone(),
            _ => LlvmVal::null_ptr(),
        }
    }

    fn emit_obligation(&mut self, cur: &mut usize, op: &ObligationOp) -> Result<()> {
        match op {
            ObligationOp::EnterScope {
                registrar,
                deadline,
            } => {
                self.module.llvm.declare(
                    "__vero_scope_enter",
                    LlvmType::Ptr,
                    vec![LlvmType::I64],
                    "",
                );
                let dl = match deadline {
                    Some(v) => {
                        let inst_val = self.val(*v);
                        self.func.extractvalue(*cur, &inst_val, 0, LlvmType::I64)
                    }
                    None => LlvmVal::int(64, u64::MAX as i128),
                };
                let handle = self
                    .func
                    .call(*cur, "@__vero_scope_enter", &[dl], LlvmType::Ptr);
                if let LocalStorage::Slot(slot) = &self.local_slots[registrar.index()] {
                    let slot = slot.clone();
                    self.func.store(*cur, &handle, &slot);
                }
            }
            ObligationOp::CancelScope { registrar } => {
                self.module.llvm.declare(
                    "__vero_scope_cancel",
                    LlvmType::Void,
                    vec![LlvmType::Ptr],
                    "",
                );
                let scope = self.load_local_ptr(*cur, *registrar);
                self.func
                    .call(*cur, "@__vero_scope_cancel", &[scope], LlvmType::Void);
            }
            ObligationOp::DrainScope { registrar } => {
                self.module.llvm.declare(
                    "__vero_scope_drain",
                    LlvmType::Void,
                    vec![LlvmType::Ptr],
                    "",
                );
                let scope = self.load_local_ptr(*cur, *registrar);
                self.func
                    .call(*cur, "@__vero_scope_drain", &[scope], LlvmType::Void);
            }
            ObligationOp::InitGpuScope { slot } => {
                if let LocalStorage::Slot(ptr) = &self.local_slots[slot.index()] {
                    let ptr = ptr.clone();
                    self.func.store(*cur, &LlvmVal::null_ptr(), &ptr);
                }
            }
            ObligationOp::DrainGpu { slot, pending } => {
                self.module.llvm.declare(
                    "__vero_gpu_drain",
                    LlvmType::Void,
                    vec![LlvmType::Ptr, LlvmType::I32],
                    "",
                );
                let slot_ptr = match &self.local_slots[slot.index()] {
                    LocalStorage::Slot(p) => p.clone(),
                    _ => LlvmVal::null_ptr(),
                };
                let code = if self.module.test_entry
                    && let Some(p_id) = pending
                {
                    let pval = self.val(*p_id);
                    let MirTy::PendingExit(spec) = self.body.values[*p_id].ty else {
                        unreachable!()
                    };
                    self.receipt(*cur, spec, &pval)
                } else {
                    LlvmVal::int(32, 0)
                };
                self.func
                    .call(*cur, "@__vero_gpu_drain", &[slot_ptr, code], LlvmType::Void);
            }
            ObligationOp::DropLocal { local } => {
                if let Some(leaves) = self.leaves.get(local).cloned() {
                    self.destroy_live(cur, &leaves);
                }
            }
            ObligationOp::DropValue { value } => self.drop_value(*cur, *value)?,
            ObligationOp::ReportError { value } => {
                let ty = self.mir_val_ty(*value).clone();
                let ptr = self.spill(*cur, &self.val(*value));
                *cur = self
                    .module
                    .render_error(&mut self.func, *cur, &ptr, &ty, false)?;
            }
            ObligationOp::EnterCancelContext { slot, deadline } => {
                self.module.llvm.declare(
                    "__vero_cleanup_enter",
                    LlvmType::Ptr,
                    vec![LlvmType::I64],
                    "",
                );
                let dl = self.val(*deadline);
                let ns = self.func.extractvalue(*cur, &dl, 0, LlvmType::I64);
                let h = self
                    .func
                    .call(*cur, "@__vero_cleanup_enter", &[ns], LlvmType::Ptr);
                if let LocalStorage::Slot(s) = &self.local_slots[slot.index()] {
                    let s = s.clone();
                    self.func.store(*cur, &h, &s);
                }
            }
            ObligationOp::ExitCancelContext { slot } => {
                self.module.llvm.declare(
                    "__vero_cleanup_exit",
                    LlvmType::Void,
                    vec![LlvmType::Ptr],
                    "",
                );
                let h = self.load_local_ptr(*cur, *slot);
                self.func
                    .call(*cur, "@__vero_cleanup_exit", &[h], LlvmType::Void);
            }
            _ => {}
        }
        Ok(())
    }

    fn spill(&mut self, bb: usize, v: &LlvmVal) -> LlvmVal {
        if !v.ty.has_abi_slot() {
            return LlvmVal::null_ptr();
        }
        let slot = self.func.alloca(&v.ty);
        self.func.store(bb, v, &slot);
        slot
    }

    fn emit_spawn(
        &mut self,
        cur: &mut usize,
        registrar_id: ValueId,
        env_id: ValueId,
        direct: FnId,
        res_ty: &Type,
    ) -> Result<LlvmVal> {
        let Type::Result { ok, err } = res_ty else {
            unreachable!("checked spawn result")
        };
        let Type::TaskHandle(task_res_ty) = ok.as_ref() else {
            unreachable!("checked TaskHandle")
        };
        let (refusal, recover) = match err.as_ref() {
            Type::Tuple(fields) => (&fields[0], true),
            ty => (ty, false),
        };
        let Type::Enum(refused_enum, _) = refusal else {
            unreachable!("checked SpawnError")
        };
        self.module.llvm.declare(
            "__vero_scope_spawn",
            LlvmType::Ptr,
            vec![
                LlvmType::Ptr,
                LlvmType::Ptr,
                LlvmType::I64,
                LlvmType::Ptr,
                LlvmType::Ptr,
                LlvmType::I64,
                LlvmType::Ptr,
            ],
            "",
        );
        let scope = self.val(registrar_id);
        let env_val = self.val(env_id);
        let env_ty = self.mir_val_ty(env_id).clone();
        let env_layout = layout_of(self.module.program, &env_ty);
        let env_ptr = if env_layout.ty.has_abi_slot() {
            let slot = self.func.alloca(&env_layout.ty);
            self.func.store(*cur, &env_val, &slot);
            slot
        } else {
            LlvmVal::null_ptr()
        };
        let res_size = layout_of(self.module.program, task_res_ty).size;
        let entry_sym = self
            .module
            .ensure_task_entry(&env_ty, direct, task_res_ty)?;
        let result_drop = self
            .module
            .glue(task_res_ty)?
            .map(LlvmVal::global_sym)
            .unwrap_or_else(LlvmVal::null_ptr);
        let handle = self.func.call(
            *cur,
            "@__vero_scope_spawn",
            &[
                scope,
                env_ptr.clone(),
                LlvmVal::int(64, env_layout.size as i128),
                LlvmVal::null_ptr(),
                LlvmVal::global_sym(entry_sym),
                LlvmVal::int(64, res_size as i128),
                result_drop,
            ],
            LlvmType::Ptr,
        );
        let admitted = self.func.icmp(*cur, "ne", &handle, &LlvmVal::null_ptr());
        let ok_bb = self.func.add_fresh_block("sp_ok");
        let err_bb = self.func.add_fresh_block("sp_err");
        let merge_bb = self.func.add_fresh_block("sp_join");
        let ok_label = self.func.blocks[ok_bb].label.clone();
        let err_label = self.func.blocks[err_bb].label.clone();
        let merge_label = self.func.blocks[merge_bb].label.clone();
        self.func.cond_br(*cur, &admitted, &ok_label, &err_label);

        let ok_val = self.emit_sum(ok_bb, res_ty, VariantId::Ok, &[handle]);
        self.func.br(ok_bb, &merge_label);

        let mut err_enum_val =
            self.emit_sum(err_bb, refusal, VariantId::Enum(*refused_enum, 0), &[]);
        if recover {
            let Type::Tuple(fields) = &env_ty else {
                unreachable!()
            };
            let pair = self.func.insertvalue(
                err_bb,
                &LlvmVal::zero(layout_of(self.module.program, err).ty),
                &err_enum_val,
                0,
            );
            let item = self.func.extractvalue(
                err_bb,
                &env_val,
                0,
                layout_of(self.module.program, &fields[0]).ty,
            );
            err_enum_val = self.func.insertvalue(err_bb, &pair, &item, 1);
            for i in (1..fields.len()).rev() {
                let field = self
                    .func
                    .gep_struct_field(err_bb, &env_layout.ty, &env_ptr, i);
                self.module
                    .drop_ptr(&mut self.func, err_bb, &field, &fields[i])?;
            }
        } else {
            self.module
                .drop_ptr(&mut self.func, err_bb, &env_ptr, &env_ty)?;
        }
        let err_val = self.emit_sum(err_bb, res_ty, VariantId::Err, &[err_enum_val]);
        self.func.br(err_bb, &merge_label);

        let res_llvm_ty = layout_of(self.module.program, res_ty).ty;
        let phi_res = self.func.fresh("spawn");
        self.func.blocks[merge_bb].phis.push(LlvmPhi {
            result: phi_res.clone(),
            ty: res_llvm_ty.clone(),
            incoming: vec![(ok_val.repr, ok_label), (err_val.repr, err_label)],
        });
        *cur = merge_bb;
        Ok(LlvmVal::local(res_llvm_ty, phi_res))
    }

    fn emit_call(
        &mut self,
        cur: &mut usize,
        plan: &CallPlan<Type>,
        span: Span,
    ) -> Result<Option<LlvmVal>> {
        match &plan.target {
            MirCallTarget::Function { id, .. }
            | MirCallTarget::Callable {
                direct: Some(id), ..
            } => {
                let callee = &self.module.program.functions[id.0];
                let mut argv = Vec::new();
                let mut consumed = None;
                if let MirCallTarget::Callable { callee: cv, .. } = plan.target {
                    let ty = self.mir_val_ty(cv).clone();
                    let ptr = match self.acquired.get(&cv) {
                        Some((p, a)) if *a != Acquisition::Move => p.clone(),
                        _ => {
                            let p = self.spill(*cur, &self.val(cv));
                            consumed = Some((p.clone(), ty.clone()));
                            p
                        }
                    };
                    argv = self
                        .module
                        .closure_operands(&mut self.func, *cur, &ptr, &ty, *id)?;
                }
                let mut ordered: Vec<(usize, LlvmVal)> = Vec::with_capacity(plan.args.len());
                for arg in &plan.args {
                    let param = &callee.params[argv.len() + arg.parameter];
                    let v = self.prepare_call_arg(*cur, arg.value, param);
                    ordered.push((arg.parameter, v));
                }
                ordered.sort_unstable_by_key(|(p, _)| *p);
                argv.extend(ordered.into_iter().map(|(_, v)| v));
                let ret_ty = layout_of(self.module.program, &callee.call_type()).ty;
                let res = self
                    .func
                    .call(*cur, &format!("@vero_fn_{}", id.0), &argv, ret_ty);
                if let Some((ptr, ty)) = consumed {
                    self.module
                        .remaining_captures(&mut self.func, *cur, &ptr, &ty, *id)?;
                }
                Ok(Some(res))
            }
            MirCallTarget::Callable {
                callee,
                direct: None,
            } => {
                let MirTy::Value(Type::FnPointer(sig)) = &self.body.values[*callee].ty else {
                    return Err(Diagnostic::invalid(
                        "V0900",
                        "expected a thin function pointer",
                    ));
                };
                let mut args: Vec<_> = plan.args.iter().collect();
                args.sort_unstable_by_key(|a| a.parameter);
                let argv: Vec<_> = args
                    .into_iter()
                    .map(|a| {
                        let (intent, ty) = &sig.params[a.parameter];
                        self.prepare_arg(*cur, a.value, super::layout::indirect_input(*intent, ty))
                    })
                    .collect();
                let ret = layout_of(self.module.program, &sig.result).ty;
                Ok(Some(self.func.call(
                    *cur,
                    &self.val(*callee).repr,
                    &argv,
                    ret,
                )))
            }
            MirCallTarget::Builtin(MirBuiltinOp::GpuDownload { registrar }) => self.emit_gpu_op(
                cur,
                GpuOp::Download,
                &plan.args,
                &plan.return_ty,
                Some(*registrar),
            ),
            MirCallTarget::Builtin(MirBuiltinOp::GpuSubmit {
                registrar, kernel, ..
            }) => self.emit_gpu_op(
                cur,
                GpuOp::Submit(*kernel),
                &plan.args,
                &plan.return_ty,
                Some(*registrar),
            ),
            MirCallTarget::Builtin(MirBuiltinOp::Checked(op)) => {
                self.emit_builtin(cur, op, &plan.args, &plan.return_ty, span)
            }
            MirCallTarget::TraitMethod { .. } => Err(Diagnostic::invalid(
                "V0900",
                "unresolved generic trait method in concrete LLVM emission",
            )),
        }
    }

    fn prepare_call_arg(
        &mut self,
        cur: usize,
        val_id: ValueId,
        param: &crate::checked::CheckedParam,
    ) -> LlvmVal {
        self.prepare_arg(cur, val_id, indirect(param))
    }

    fn prepare_arg(&mut self, cur: usize, val_id: ValueId, by_ref: bool) -> LlvmVal {
        let v = self.val(val_id);
        if by_ref && !matches!(self.body.values[val_id].ty, MirTy::PlaceRef(_)) {
            if v.ty.has_abi_slot() {
                let slot = self.func.alloca(&v.ty);
                self.func.store(cur, &v, &slot);
                slot
            } else {
                LlvmVal::null_ptr()
            }
        } else {
            v
        }
    }

    fn emit_builtin(
        &mut self,
        cur: &mut usize,
        op: &BuiltinOp,
        args: &[crate::mir::CallArg],
        ret_ty: &Type,
        span: Span,
    ) -> Result<Option<LlvmVal>> {
        match op {
            BuiltinOp::Assert => {
                let cond = self.val(args[0].value);
                self.emit_require(cur, &cond, span, "assertion failed");
                Ok(None)
            }
            BuiltinOp::Trap => {
                self.emit_trap_in(*cur, span, "explicit trap");
                Ok(None)
            }
            BuiltinOp::Drop => {
                self.drop_value(*cur, args[0].value)?;
                Ok(None)
            }
            BuiltinOp::Len => {
                let v = self.val(args[0].value);
                let ty = self.mir_val_ty(args[0].value);
                let len = match ty {
                    Type::Array { len, .. } => LlvmVal::int(64, len.array_length() as i128),
                    Type::Str | Type::Span(_) | Type::MutSpan(_) | Type::List(_) => {
                        self.func.extractvalue(*cur, &v, 1, LlvmType::I64)
                    }
                    _ => LlvmVal::int(64, 0),
                };
                Ok(Some(len))
            }
            BuiltinOp::IsEmpty => {
                let v = self.val(args[0].value);
                let ty = self.mir_val_ty(args[0].value);
                let len = match ty {
                    Type::Array { len, .. } => LlvmVal::int(64, len.array_length() as i128),
                    Type::Str | Type::Span(_) | Type::MutSpan(_) | Type::List(_) => {
                        self.func.extractvalue(*cur, &v, 1, LlvmType::I64)
                    }
                    _ => LlvmVal::int(64, 0),
                };
                Ok(Some(self.func.icmp(*cur, "eq", &len, &LlvmVal::int(64, 0))))
            }
            BuiltinOp::Text(TextOp::Release) => {
                self.module.llvm.declare(
                    "__vero_text_release",
                    LlvmType::Void,
                    vec![LlvmType::Ptr],
                    "",
                );
                let mut owner = self.val(args[0].value);
                if matches!(self.body.values[args[0].value].ty, MirTy::PlaceRef(_)) {
                    owner = self.func.load(*cur, &owner, LlvmType::Ptr);
                }
                self.func
                    .call(*cur, "@__vero_text_release", &[owner], LlvmType::Void);
                Ok(None)
            }
            BuiltinOp::Text(TextOp::BuilderCapacity) if args.is_empty() => {
                Ok(Some(LlvmVal::null_ptr()))
            }
            BuiltinOp::Text(TextOp::BuilderFinish) => Ok(Some(self.val(args[0].value))),
            BuiltinOp::Text(TextOp::StrView) => {
                self.module.llvm.declare(
                    "__vero_text_view",
                    LlvmType::Void,
                    vec![LlvmType::Ptr, LlvmType::Ptr],
                    "",
                );
                let ty = layout_of(self.module.program, ret_ty).ty;
                let slot = self.func.alloca(&ty);
                self.func.call(
                    *cur,
                    "@__vero_text_view",
                    &[self.val(args[0].value), slot.clone()],
                    LlvmType::Void,
                );
                Ok(Some(self.func.load(*cur, &slot, ty)))
            }
            BuiltinOp::Text(TextOp::BuilderAppend) => {
                self.module.llvm.declare(
                    "__vero_builder_push",
                    LlvmType::I32,
                    vec![LlvmType::Ptr, LlvmType::Ptr, LlvmType::I64],
                    "",
                );
                let view = self.val(args[1].value);
                let ptr = self.func.extractvalue(*cur, &view, 0, LlvmType::Ptr);
                let len = self.func.extractvalue(*cur, &view, 1, LlvmType::I64);
                let status = self.func.call(
                    *cur,
                    "@__vero_builder_push",
                    &[self.val(args[0].value), ptr, len],
                    LlvmType::I32,
                );
                let ok = self.func.icmp(*cur, "eq", &status, &LlvmVal::int(32, 0));
                let Type::Result { err, .. } = ret_ty else {
                    unreachable!()
                };
                let success = self.emit_sum(*cur, ret_ty, VariantId::Ok, &[]);
                let failure = self.emit_sum(
                    *cur,
                    ret_ty,
                    VariantId::Err,
                    &[LlvmVal::zero(layout_of(self.module.program, err).ty)],
                );
                Ok(Some(self.func.select(*cur, &ok, &success, &failure)))
            }
            BuiltinOp::Text(TextOp::Validate) => {
                self.module.llvm.declare(
                    "__vero_utf8",
                    LlvmType::I32,
                    vec![LlvmType::Ptr, LlvmType::I64],
                    "",
                );
                let view = self.val(args[0].value);
                let ptr = self.func.extractvalue(*cur, &view, 0, LlvmType::Ptr);
                let len = self.func.extractvalue(*cur, &view, 1, LlvmType::I64);
                let status = self
                    .func
                    .call(*cur, "@__vero_utf8", &[ptr, len], LlvmType::I32);
                let ok_cond = self.func.icmp(*cur, "eq", &status, &LlvmVal::int(32, 0));
                let ok_bb = self.func.add_fresh_block("utf_ok");
                let err_bb = self.func.add_fresh_block("utf_err");
                let join_bb = self.func.add_fresh_block("utf_join");
                let ok_l = self.func.blocks[ok_bb].label.clone();
                let err_l = self.func.blocks[err_bb].label.clone();
                let join_l = self.func.blocks[join_bb].label.clone();
                self.func.cond_br(*cur, &ok_cond, &ok_l, &err_l);

                let ok_v = self.emit_sum(ok_bb, ret_ty, VariantId::Ok, &[view]);
                self.func.br(ok_bb, &join_l);

                let Type::Result { err, .. } = ret_ty else {
                    unreachable!()
                };
                let err_zero = LlvmVal::zero(layout_of(self.module.program, err).ty);
                let err_v = self.emit_sum(err_bb, ret_ty, VariantId::Err, &[err_zero]);
                self.func.br(err_bb, &join_l);

                let res_ty = layout_of(self.module.program, ret_ty).ty;
                let phi = self.func.fresh("utf");
                self.func.blocks[join_bb].phis.push(LlvmPhi {
                    result: phi.clone(),
                    ty: res_ty.clone(),
                    incoming: vec![(ok_v.repr, ok_l), (err_v.repr, err_l)],
                });
                *cur = join_bb;
                Ok(Some(LlvmVal::local(res_ty, phi)))
            }
            BuiltinOp::DisplayScalar(Some(write))
                if args.len() == 2 && matches!(self.mir_val_ty(args[0].value), Type::Str) =>
            {
                let sink = self.val(args[1].value);
                let text = self.val(args[0].value);
                let ret = layout_of(self.module.program, ret_ty).ty;
                Ok(Some(self.func.call(
                    *cur,
                    &format!("@vero_fn_{}", write.0),
                    &[sink, text],
                    ret,
                )))
            }
            BuiltinOp::Io(IoOp::StandardStream) => Ok(Some(LlvmVal::zero(
                layout_of(self.module.program, ret_ty).ty,
            ))),
            BuiltinOp::Io(IoOp::StandardFlush) => {
                Ok(Some(self.emit_sum(*cur, ret_ty, VariantId::Ok, &[])))
            }
            BuiltinOp::Io(IoOp::StandardWrite { stderr }) => {
                self.module.llvm.declare(
                    "__vero_standard_write",
                    LlvmType::I32,
                    vec![LlvmType::I32, LlvmType::Ptr, LlvmType::I64],
                    "",
                );
                let buf = self.val(args[1].value);
                let ptr = self.func.extractvalue(*cur, &buf, 0, LlvmType::Ptr);
                let len = self.func.extractvalue(*cur, &buf, 1, LlvmType::I64);
                let fd = LlvmVal::int(32, if *stderr { 2 } else { 1 });
                let status = self.func.call(
                    *cur,
                    "@__vero_standard_write",
                    &[fd, ptr, len],
                    LlvmType::I32,
                );
                Ok(Some(self.emit_io_result(
                    cur,
                    ret_ty,
                    &status,
                    IoErrorTag::Write,
                )))
            }
            BuiltinOp::Print {
                sink: Some(sink_ty),
                write: Some(write_fn),
                renders,
            } => {
                use crate::checked::print_slot::{CONTINUATION, SINK, VALUE, WRITER};
                let mut destination = None;
                let mut options = [None, None];
                let mut values = Vec::new();
                let mut methods = renders.iter();
                for arg in args {
                    match arg.parameter {
                        SINK => destination = Some(self.val(arg.value)),
                        WRITER => {
                            let writer_ptr = self.val(arg.value);
                            let adapter_ty = layout_of(self.module.program, sink_ty).ty;
                            let adapter = self.func.insertvalue(
                                *cur,
                                &LlvmVal::zero(adapter_ty.clone()),
                                &writer_ptr,
                                0,
                            );
                            let slot = self.func.alloca(&adapter_ty);
                            self.func.store(*cur, &adapter, &slot);
                            destination = Some(slot);
                        }
                        VALUE | CONTINUATION => {
                            let method = *methods.next().unwrap();
                            let param = &self.module.program.functions[method.0].params[0];
                            let v = self.prepare_call_arg(*cur, arg.value, param);
                            values.push((arg.parameter == VALUE, method, v));
                        }
                        p => options[p] = Some(self.val(arg.value)),
                    }
                }
                let sink_ptr = destination.unwrap_or_else(|| {
                    let sty = layout_of(self.module.program, sink_ty).ty;
                    if sty.has_abi_slot() {
                        let slot = self.func.alloca(&sty);
                        self.func.store(*cur, &LlvmVal::zero(sty), &slot);
                        slot
                    } else {
                        LlvmVal::null_ptr()
                    }
                });
                let [sep, end] = options.map(Option::unwrap);
                let w_ret_ty = layout_of(
                    self.module.program,
                    &self.module.program.functions[write_fn.0].call_type(),
                )
                .ty;
                let result_slot = self.func.alloca(&w_ret_ty);
                let done_bb = self.func.add_fresh_block("pr_done");
                let done_label = self.func.blocks[done_bb].label.clone();

                for (i, (starts_val, method, val)) in values.into_iter().enumerate() {
                    if i != 0 && starts_val {
                        let out = self.func.call(
                            *cur,
                            &format!("@vero_fn_{}", write_fn.0),
                            &[sink_ptr.clone(), sep.clone()],
                            w_ret_ty.clone(),
                        );
                        self.func.store(*cur, &out, &result_slot);
                        let tag = self.func.extractvalue(*cur, &out, 0, LlvmType::I32);
                        let ok = self.func.icmp(*cur, "eq", &tag, &LlvmVal::int(32, 0));
                        let next_bb = self.func.add_fresh_block("pr_n");
                        let next_label = self.func.blocks[next_bb].label.clone();
                        self.func.cond_br(*cur, &ok, &next_label, &done_label);
                        *cur = next_bb;
                    }
                    let out = self.func.call(
                        *cur,
                        &format!("@vero_fn_{}", method.0),
                        &[val, sink_ptr.clone()],
                        w_ret_ty.clone(),
                    );
                    self.func.store(*cur, &out, &result_slot);
                    let tag = self.func.extractvalue(*cur, &out, 0, LlvmType::I32);
                    let ok = self.func.icmp(*cur, "eq", &tag, &LlvmVal::int(32, 0));
                    let next_bb = self.func.add_fresh_block("pr_n");
                    let next_label = self.func.blocks[next_bb].label.clone();
                    self.func.cond_br(*cur, &ok, &next_label, &done_label);
                    *cur = next_bb;
                }
                let final_out = self.func.call(
                    *cur,
                    &format!("@vero_fn_{}", write_fn.0),
                    &[sink_ptr, end],
                    w_ret_ty.clone(),
                );
                self.func.store(*cur, &final_out, &result_slot);
                self.func.br(*cur, &done_label);
                *cur = done_bb;
                Ok(Some(self.func.load(*cur, &result_slot, w_ret_ty)))
            }
            BuiltinOp::ScopeCancel => {
                self.module.llvm.declare(
                    "__vero_scope_request_cancel",
                    LlvmType::Void,
                    vec![LlvmType::Ptr],
                    "",
                );
                let scope = self.val(args[0].value);
                self.func.call(
                    *cur,
                    "@__vero_scope_request_cancel",
                    &[scope],
                    LlvmType::Void,
                );
                Ok(None)
            }
            BuiltinOp::ScopeIsCancelled => {
                self.module.llvm.declare(
                    "__vero_scope_is_cancelled",
                    LlvmType::I1,
                    vec![LlvmType::Ptr],
                    "",
                );
                let scope = self.val(args[0].value);
                Ok(Some(self.func.call(
                    *cur,
                    "@__vero_scope_is_cancelled",
                    &[scope],
                    LlvmType::I1,
                )))
            }
            BuiltinOp::Gpu(gpu_op) => self.emit_gpu_op(cur, *gpu_op, args, ret_ty, None),
            other => Err(Diagnostic::invalid(
                "V0900",
                format!("builtin {other:?} is outside the Stage 1 direct-LLVM vertical slice"),
            )),
        }
    }

    fn emit_io_result(
        &mut self,
        cur: &mut usize,
        ret_ty: &Type,
        status: &LlvmVal,
        tag: IoErrorTag,
    ) -> LlvmVal {
        let ok = self.func.icmp(*cur, "eq", status, &LlvmVal::int(32, 0));
        let ok_bb = self.func.add_fresh_block("io_ok");
        let err_bb = self.func.add_fresh_block("io_err");
        let join_bb = self.func.add_fresh_block("io_join");
        let ok_l = self.func.blocks[ok_bb].label.clone();
        let err_l = self.func.blocks[err_bb].label.clone();
        let join_l = self.func.blocks[join_bb].label.clone();
        self.func.cond_br(*cur, &ok, &ok_l, &err_l);

        let ok_val = self.emit_sum(ok_bb, ret_ty, VariantId::Ok, &[]);
        self.func.br(ok_bb, &join_l);

        let Type::Result { err, .. } = ret_ty else {
            unreachable!()
        };
        let Type::Enum(err_enum, _) = err.as_ref() else {
            unreachable!()
        };
        let io_err = self.emit_sum(err_bb, err, VariantId::Enum(*err_enum, tag as usize), &[]);
        let err_val = self.emit_sum(err_bb, ret_ty, VariantId::Err, &[io_err]);
        self.func.br(err_bb, &join_l);

        let res_ty = layout_of(self.module.program, ret_ty).ty;
        let phi = self.func.fresh("io");
        self.func.blocks[join_bb].phis.push(LlvmPhi {
            result: phi.clone(),
            ty: res_ty.clone(),
            incoming: vec![(ok_val.repr, ok_l), (err_val.repr, err_l)],
        });
        *cur = join_bb;
        LlvmVal::local(res_ty, phi)
    }

    fn emit_gpu_op(
        &mut self,
        cur: &mut usize,
        op: GpuOp,
        args: &[crate::mir::CallArg],
        ret_ty: &Type,
        registrar: Option<LocalId>,
    ) -> Result<Option<LlvmVal>> {
        let mut ordered: Vec<(usize, LlvmVal)> = args
            .iter()
            .map(|a| {
                let value = self.val(a.value);
                let value = match &self.body.values[a.value].ty {
                    MirTy::PlaceRef(ty) => {
                        self.func
                            .load(*cur, &value, layout_of(self.module.program, ty).ty)
                    }
                    _ => value,
                };
                (a.parameter, value)
            })
            .collect();
        ordered.sort_by_key(|(p, _)| *p);
        let v: Vec<LlvmVal> = ordered.into_iter().map(|(_, val)| val).collect();

        match op {
            GpuOp::Span | GpuOp::SpanMut | GpuOp::AsSpan => {
                let ptr = self.func.extractvalue(*cur, &v[0], 0, LlvmType::Ptr);
                let len = self.func.extractvalue(*cur, &v[0], 1, LlvmType::I64);
                let rty = layout_of(self.module.program, ret_ty).ty;
                let a = self.func.insertvalue(*cur, &LlvmVal::zero(rty), &ptr, 0);
                Ok(Some(self.func.insertvalue(*cur, &a, &len, 1)))
            }
            GpuOp::Len => Ok(Some(self.func.extractvalue(*cur, &v[0], 1, LlvmType::I64))),
            GpuOp::Open => {
                self.module
                    .llvm
                    .declare("__vero_gpu_open", LlvmType::Ptr, vec![LlvmType::Ptr], "");
                let status_slot = self.func.alloca(&LlvmType::I32);
                let ptr = self.func.call(
                    *cur,
                    "@__vero_gpu_open",
                    std::slice::from_ref(&status_slot),
                    LlvmType::Ptr,
                );
                let status = self.func.load(*cur, &status_slot, LlvmType::I32);
                Ok(Some(
                    self.emit_gpu_resource(cur, ret_ty, &status, ptr, None),
                ))
            }
            GpuOp::Upload => {
                self.module.llvm.declare(
                    "__vero_gpu_buffer",
                    LlvmType::Ptr,
                    vec![
                        LlvmType::Ptr,
                        LlvmType::I64,
                        LlvmType::I64,
                        LlvmType::Ptr,
                        LlvmType::I32,
                        LlvmType::Ptr,
                    ],
                    "",
                );
                let Type::Result { ok, .. } = ret_ty else {
                    unreachable!()
                };
                let Some((GpuType::Buffer, [elem])) = self.module.program.gpu.descriptor(ok) else {
                    unreachable!()
                };
                let stride = layout_of(self.module.program, elem).size;
                let device = self.func.extractvalue(*cur, &v[0], 0, LlvmType::Ptr);
                let src_ty = self.mir_val_ty(args[1].value).clone();
                let (data_ptr, len) = match src_ty {
                    Type::Array { len, .. } => {
                        let slot = self.func.alloca(&v[1].ty);
                        self.func.store(*cur, &v[1], &slot);
                        (slot, LlvmVal::int(64, len.array_length() as i128))
                    }
                    _ => (
                        self.func.extractvalue(*cur, &v[1], 0, LlvmType::Ptr),
                        self.func.extractvalue(*cur, &v[1], 1, LlvmType::I64),
                    ),
                };
                let status_slot = self.func.alloca(&LlvmType::I32);
                let ptr = self.func.call(
                    *cur,
                    "@__vero_gpu_buffer",
                    &[
                        device,
                        len.clone(),
                        LlvmVal::int(64, stride as i128),
                        data_ptr,
                        LlvmVal::int(32, 1),
                        status_slot.clone(),
                    ],
                    LlvmType::Ptr,
                );
                let status = self.func.load(*cur, &status_slot, LlvmType::I32);
                Ok(Some(self.emit_gpu_resource(
                    cur,
                    ret_ty,
                    &status,
                    ptr,
                    Some(len),
                )))
            }
            GpuOp::Download => {
                self.module.llvm.declare(
                    "__vero_gpu_download",
                    LlvmType::Ptr,
                    vec![
                        LlvmType::Ptr,
                        LlvmType::Ptr,
                        LlvmType::I64,
                        LlvmType::Ptr,
                        LlvmType::I64,
                        LlvmType::Ptr,
                        LlvmType::Ptr,
                    ],
                    "",
                );
                let device = self.func.extractvalue(*cur, &v[0], 0, LlvmType::Ptr);
                let src_ptr = self.func.extractvalue(*cur, &v[1], 0, LlvmType::Ptr);
                let src_len = self.func.extractvalue(*cur, &v[1], 1, LlvmType::I64);
                let dst_ptr = self.func.extractvalue(*cur, &v[2], 0, LlvmType::Ptr);
                let dst_len = self.func.extractvalue(*cur, &v[2], 1, LlvmType::I64);
                let Some(LocalStorage::Slot(gpu_slot)) =
                    registrar.map(|r| &self.local_slots[r.index()])
                else {
                    return Err(Diagnostic::invalid(
                        "V0901",
                        "missing GPU readback registrar",
                    ));
                };
                let status_slot = self.func.alloca(&LlvmType::I32);
                let ptr = self.func.call(
                    *cur,
                    "@__vero_gpu_download",
                    &[
                        device,
                        src_ptr,
                        src_len,
                        dst_ptr,
                        dst_len,
                        gpu_slot.clone(),
                        status_slot.clone(),
                    ],
                    LlvmType::Ptr,
                );
                let status = self.func.load(*cur, &status_slot, LlvmType::I32);
                Ok(Some(
                    self.emit_gpu_resource(cur, ret_ty, &status, ptr, None),
                ))
            }
            GpuOp::Wait => {
                self.module
                    .llvm
                    .declare("__vero_gpu_wait", LlvmType::I32, vec![LlvmType::Ptr], "");
                let handle = self.func.extractvalue(*cur, &v[0], 0, LlvmType::Ptr);
                let status = self
                    .func
                    .call(*cur, "@__vero_gpu_wait", &[handle], LlvmType::I32);
                Ok(Some(self.emit_gpu_result(cur, ret_ty, &status, None)))
            }
            other => Err(Diagnostic::invalid(
                "V0900",
                format!("GPU op {other:?} is outside the Stage 1 vertical slice"),
            )),
        }
    }

    fn emit_gpu_resource(
        &mut self,
        cur: &mut usize,
        ret_ty: &Type,
        status: &LlvmVal,
        ptr: LlvmVal,
        len: Option<LlvmVal>,
    ) -> LlvmVal {
        let Type::Result { ok, .. } = ret_ty else {
            unreachable!()
        };
        let ok_ty = layout_of(self.module.program, ok).ty;
        let mut res = self.func.insertvalue(*cur, &LlvmVal::zero(ok_ty), &ptr, 0);
        if let Some(len) = len {
            res = self.func.insertvalue(*cur, &res, &len, 1);
        }
        self.emit_gpu_result(cur, ret_ty, status, Some(res))
    }

    fn emit_gpu_result(
        &mut self,
        cur: &mut usize,
        ret_ty: &Type,
        status: &LlvmVal,
        value: Option<LlvmVal>,
    ) -> LlvmVal {
        let ok = self.func.icmp(*cur, "eq", status, &LlvmVal::int(32, -1));
        let ok_bb = self.func.add_fresh_block("gpu_ok");
        let err_bb = self.func.add_fresh_block("gpu_err");
        let join_bb = self.func.add_fresh_block("gpu_join");
        let ok_l = self.func.blocks[ok_bb].label.clone();
        let err_l = self.func.blocks[err_bb].label.clone();
        let join_l = self.func.blocks[join_bb].label.clone();
        self.func.cond_br(*cur, &ok, &ok_l, &err_l);

        let ok_fields = value.map(|v| vec![v]).unwrap_or_default();
        let ok_val = self.emit_sum(ok_bb, ret_ty, VariantId::Ok, &ok_fields);
        self.func.br(ok_bb, &join_l);

        let Type::Result { err, .. } = ret_ty else {
            unreachable!()
        };
        let err_ty = layout_of(self.module.program, err).ty;
        let err_slot = self.func.alloca(&err_ty);
        self.func
            .store(err_bb, &LlvmVal::zero(err_ty.clone()), &err_slot);
        let tag_ptr = self.func.gep_struct_field(err_bb, &err_ty, &err_slot, 0);
        self.func.store(err_bb, status, &tag_ptr);
        let err_enum = self.func.load(err_bb, &err_slot, err_ty);
        let err_val = self.emit_sum(err_bb, ret_ty, VariantId::Err, &[err_enum]);
        self.func.br(err_bb, &join_l);

        let res_ty = layout_of(self.module.program, ret_ty).ty;
        let phi = self.func.fresh("gpu");
        self.func.blocks[join_bb].phis.push(LlvmPhi {
            result: phi.clone(),
            ty: res_ty.clone(),
            incoming: vec![(ok_val.repr, ok_l), (err_val.repr, err_l)],
        });
        *cur = join_bb;
        LlvmVal::local(res_ty, phi)
    }

    fn emit_terminator(&mut self, cur: usize, term: &Terminator) -> Result<()> {
        match term {
            Terminator::Goto(edge) => {
                self.emit_edge_br(cur, edge);
            }
            Terminator::Branch { condition, yes, no } => {
                let cond = self.val(*condition);
                let yl = self.edge_label(cur, yes);
                let nl = self.edge_label(cur, no);
                self.func.cond_br(cur, &cond, &yl, &nl);
            }
            Terminator::SwitchVariant {
                value,
                arms,
                default,
            } => {
                let v = self.val(*value);
                let tag = self.func.extractvalue(cur, &v, 0, LlvmType::I32);
                let mut cases = Vec::new();
                for arm in arms {
                    let l = self.edge_label(cur, &arm.edge);
                    cases.push((variant_tag(arm.variant), l));
                }
                let def_label = if let Some(d) = default {
                    self.edge_label(cur, d)
                } else {
                    let u = self.func.add_fresh_block("sw_unreach");
                    self.func.unreachable(u);
                    self.func.blocks[u].label.clone()
                };
                self.func.switch_i32(cur, &tag, &def_label, &cases);
            }
            Terminator::OpenAccessor(open_id) => {
                let edge = self.body.semantics.opens[*open_id].provider_entry.clone();
                self.emit_edge_br(cur, &edge);
            }
            Terminator::AccessorYield(yield_id) => {
                let edge = self.body.semantics.yields[*yield_id].caller_body.clone();
                self.emit_edge_br(cur, &edge);
            }
            Terminator::Resume(resume_id) => {
                let plan = self.body.semantics.resumes[*resume_id].clone();
                if plan.is_direct() {
                    // Singleton / single-yield: ZERO continuation tag even at O0!
                    self.emit_edge_br(cur, &plan.targets[0].edge);
                } else {
                    let tag = self.val(plan.site_tag.expect("multi-yield site tag"));
                    let mut cases = Vec::new();
                    for t in &plan.targets {
                        cases.push((t.site_index, self.edge_label(cur, &t.edge)));
                    }
                    self.checked_switch(cur, &tag, &cases);
                }
            }
            Terminator::DispatchPending(dispatch_id) => {
                let plan = self.body.semantics.dispatches[*dispatch_id].clone();
                if plan.is_direct() || plan.arms.len() == 1 {
                    // Singleton pending exit: ZERO continuation tag even at O0!
                    self.emit_edge_br(cur, &plan.arms[0].edge);
                } else {
                    let pval = self.val(plan.pending.expect("tagged pending exit"));
                    let tag = self.func.extractvalue(cur, &pval, 0, LlvmType::I32);
                    let mut cases = Vec::new();
                    for arm in &plan.arms {
                        cases.push((arm.route_index, self.edge_label(cur, &arm.edge)));
                    }
                    self.checked_switch(cur, &tag, &cases);
                }
            }
            Terminator::Return(val) => {
                let v = val.map(|id| self.val(id));
                self.func.ret(cur, v.as_ref());
            }
            Terminator::Trap(trap_id) => {
                let plan = &self.body.semantics.traps[*trap_id];
                let span = self.body.source.span(plan.origin);
                let msg = plan.message.clone();
                self.emit_trap_in(cur, span, &msg);
            }
            Terminator::Checked { .. } => {
                return Err(Diagnostic::invalid(
                    "V0900",
                    "unsupported checked MIR terminator in direct LLVM emission",
                ));
            }
            Terminator::Unreachable => {
                self.func.unreachable(cur);
            }
        }
        Ok(())
    }
}

fn payload_ptr(
    program: &CheckedProgram,
    f: &mut LlvmFunction,
    bb: usize,
    ptr: &LlvmVal,
    ty: &Type,
    variant: VariantId,
    field: usize,
) -> LlvmVal {
    let storage = f.gep_struct_field(bb, &layout_of(program, ty).ty, ptr, 1);
    let fields = variant_fields(program, ty, variant)
        .into_iter()
        .map(|t| layout_of(program, t).ty)
        .collect();
    f.gep_struct_field(bb, &LlvmType::Struct(fields), &storage, field)
}

fn field_type(program: &CheckedProgram, ty: &Type, field: usize) -> Type {
    match ty {
        Type::Struct(id, _) => program.structs[id.0].fields[field].ty.clone(),
        Type::Tuple(elems) => elems[field].clone(),
        _ => Type::Void,
    }
}
