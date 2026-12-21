//! Thin owned boxes and LLVM fat-pointer dispatch.

use super::{
    CheckedParam, Function, Module, ParamIntent, Span, Type, UNIT, Value, VariantId, indirect,
    layout, parameter_abi,
};
use crate::checked::{Acquisition, BoxOp, CheckedArgument, Erasure, FnId};
use crate::lower::{Vtable, VtableEntry};
use std::fmt::Write;

const PTR: &str = "!llvm.ptr";

impl Module<'_> {
    pub(super) fn emit_box_zst(&self, text: &mut String) {
        for align in &self.box_zst {
            writeln!(text, "  llvm.mlir.global private @box_zst_{align}(0 : i8) {{alignment = {align} : i64}} : i8").unwrap();
        }
    }

    pub(super) fn emit_vtables(&mut self, tables: &[Vtable], globals: &mut String) {
        for (index, table) in tables.iter().enumerate() {
            let drop = format!("vero_vtable_{index}_drop");
            let data = Value {
                name: "%data".into(),
                ir: PTR.into(),
            };
            let mut thunk = Function::new(self, Type::Void);
            thunk.drop_ptr(&data, &table.payload);
            thunk.free_box_data(&data, &table.payload);
            let unit = thunk.unit();
            thunk.ret(&unit);
            thunk.finish_abi(&format!("internal @{drop}"), "%data: !llvm.ptr");

            let ir = format!("!llvm.array<{} x ptr>", table.methods.len() + 1);
            writeln!(globals, "  llvm.mlir.global internal constant @vero_vtable_{index}() : {ir} {{\n    %empty = llvm.mlir.undef : {ir}").unwrap();
            let mut symbols = vec![drop];
            for (slot, entry) in table.methods.iter().enumerate() {
                let symbol = format!("vero_vtable_{index}_method_{slot}");
                match entry {
                    VtableEntry::Method(id, result) => {
                        self.emit_vtable_method(&symbol, *id, result, &table.payload, &data)
                    }
                    VtableEntry::Invoke { direct, signature } => {
                        self.emit_invoke(&symbol, *direct, signature, &table.payload, &data)
                    }
                }
                symbols.push(symbol);
            }
            for (slot, symbol) in symbols.into_iter().enumerate() {
                let prev = if slot == 0 {
                    "%empty".into()
                } else {
                    format!("%t{}", slot - 1)
                };
                writeln!(globals, "    %f{slot} = llvm.mlir.addressof @{symbol} : !llvm.ptr\n    %t{slot} = llvm.insertvalue %f{slot}, {prev}[{slot}] : {ir}").unwrap();
            }
            writeln!(
                globals,
                "    llvm.return %t{} : {ir}\n  }}",
                table.methods.len()
            )
            .unwrap();
        }
    }

    fn emit_invoke(
        &mut self,
        symbol: &str,
        direct: Option<FnId>,
        signature: &crate::checked::CallableSignature,
        payload: &Type,
        data: &Value,
    ) {
        let mut args = vec!["%data: !llvm.ptr".into()];
        let mut thunk = Function::new(self, signature.result.clone());
        let mut operands = direct
            .map(|id| thunk.closure_operands(data, payload, id))
            .unwrap_or_default();
        for (index, (intent, ty)) in signature.params.iter().enumerate() {
            let name = format!("%arg{index}");
            let ir = super::input_abi(thunk.module.program, *intent, ty);
            args.push(format!("{name}: {ir}"));
            operands.push(Value { name, ir });
        }
        let ret = thunk.ty(&signature.result);
        let result = if let Some(id) = direct {
            thunk.call(&format!("vero_fn_{}", id.0), &operands, &ret)
        } else {
            let pointer = thunk.load(data, &thunk.ty(payload));
            thunk.indirect_callback(&pointer, payload, &operands, &ret)
        };
        if let Some(result) = thunk.call_result(result, &signature.result) {
            if signature.mode == crate::checked::CallableMode::Once {
                if let Some(id) = direct {
                    thunk.drop_remaining_captures(data, payload, id);
                } else if payload
                    .boxed_callable()
                    .is_some_and(|sig| sig.mode != crate::checked::CallableMode::Once)
                {
                    thunk.drop_ptr(data, payload);
                }
                thunk.free_box_data(data, payload);
            }
            thunk.ret(&result);
        }
        thunk.finish_abi(&format!("internal @{symbol}"), &args.join(", "));
    }

    fn emit_vtable_method(
        &mut self,
        symbol: &str,
        id: FnId,
        abi_result: &Type,
        payload: &Type,
        data: &Value,
    ) {
        let f = &self.program.functions[id.0];
        let ret = f.call_type();
        let mut args = vec!["%data: !llvm.ptr".into()];
        let mut operands = Vec::with_capacity(f.params.len());
        let receiver = &f.params[0];
        let mut thunk = Function::new(self, abi_result.clone());
        let recv = if indirect(receiver) {
            data.clone()
        } else if layout::of(thunk.module.program, payload).size == 0 {
            thunk.zero(&thunk.ty(payload))
        } else {
            thunk.load(data, &thunk.ty(payload))
        };
        operands.push(recv);
        if receiver.intent == ParamIntent::Take {
            // The implementation owns the moved payload, not its former allocation.
            thunk.free_box_data(data, payload);
        }
        for (i, param) in f.params.iter().enumerate().skip(1) {
            let name = format!("%arg{i}");
            let ir = parameter_abi(thunk.module.program, param);
            args.push(format!("{name}: {ir}"));
            operands.push(Value { name, ir });
        }
        let result = thunk.call(&format!("vero_fn_{}", id.0), &operands, &thunk.ty(&ret));
        if let Some(result) = thunk.call_result(result, &ret) {
            let result = if ret != *abi_result {
                debug_assert!(
                    matches!(&ret, Type::Result { ok, err } if **ok == *abi_result && **err == Type::Never)
                );
                thunk.payload(&result, &ret, VariantId::Ok)
            } else {
                result
            };
            thunk.ret(&result);
        }
        thunk.finish_abi(&format!("internal @{symbol}"), &args.join(", "));
    }
}

impl<'p> Function<'_, 'p> {
    pub(super) fn box_payload_ptr(
        &mut self,
        ptr: &Value,
        ty: &'p Type,
    ) -> Option<(Value, &'p Type)> {
        let Type::Box(elem) = ty else {
            unreachable!("checked Box projection")
        };
        Some((self.load(ptr, PTR), elem))
    }

    pub(super) fn box_operation(
        &mut self,
        op: BoxOp,
        args: &'p [CheckedArgument],
        ty: &Type,
        span: Span,
    ) -> Option<Value> {
        let arg = &args[0].value;
        let item = self.expr(arg)?;
        if op == BoxOp::IntoInner {
            let value = if layout::of(self.module.program, ty).size == 0 {
                self.zero(&self.ty(ty))
            } else {
                self.load(&item, &self.ty(ty))
            };
            self.free_box_data(&item, ty);
            return Some(value);
        }
        let storage = layout::of(self.module.program, &arg.ty);
        if storage.size == 0 {
            self.module.box_zst.insert(storage.align);
            let data = self.value(
                PTR,
                format!("llvm.mlir.addressof @box_zst_{} : {PTR}", storage.align),
            );
            return Some(if op == BoxOp::NewRecover {
                self.sum(ty, VariantId::Ok, &[(0, data)])
            } else {
                data
            });
        }
        self.module.alloc_zeroed = true;
        let size = self.int("i64", storage.size);
        let align = self.int("i64", storage.align);
        let data = self.call("__vero_alloc_zeroed", &[size, align], PTR);
        let null = self.zero(PTR);
        let accepted = self.icmp("ne", &data, &null);
        if op == BoxOp::ClonePayload {
            self.require(&accepted, span, "Box allocation refused");
            self.store(&data, &item);
            return Some(data);
        }
        self.choose(
            &accepted,
            &self.ty(ty),
            |this| {
                this.store(&data, &item);
                Some(this.sum(ty, VariantId::Ok, &[(0, data)]))
            },
            |this| Some(this.unaccepted_item(ty, &item)),
        )
    }

    fn free_box_data(&mut self, data: &Value, elem: &Type) {
        let storage = layout::of(self.module.program, elem);
        if storage.size != 0 {
            let size = self.int("i64", storage.size);
            let align = self.int("i64", storage.align);
            self.call("__vero_dealloc", &[data.clone(), size, align], UNIT);
        }
    }

    pub(super) fn drop_box(&mut self, ptr: &Value, elem: &Type) {
        if matches!(elem, Type::Dyn(_) | Type::Callable(_)) {
            let fat = self.load(ptr, layout::ERASED);
            let (data, function) = self.vtable_slot(&fat, 0);
            self.emit_call(&function.name, "!llvm.ptr, ", &[data], UNIT);
        } else {
            let data = self.load(ptr, PTR);
            self.drop_ptr(&data, elem);
            self.free_box_data(&data, elem);
        }
    }

    pub(super) fn erase(
        &mut self,
        target: &Erasure,
        arg: &'p CheckedArgument,
        ty: &Type,
    ) -> Option<Value> {
        let index = match target {
            Erasure::Reborrow => {
                if matches!(ty, Type::Dyn(_)) && matches!(arg.value.ty, Type::Box(_)) {
                    let owner = self.address(&arg.value)?;
                    return Some(self.load(&owner, layout::ERASED));
                }
                return self.expr(&arg.value);
            }
            Erasure::Native(index) => *index,
            Erasure::Concrete(_) | Erasure::Callable(_) => {
                unreachable!("checked erasure must specialize")
            }
        };
        let data = if matches!(ty, Type::Box(_)) {
            debug_assert_eq!(arg.acquisition, Acquisition::Move);
            self.expr(&arg.value)?
        } else {
            self.address(&arg.value)?
        };
        let table = self.value(
            PTR,
            format!("llvm.mlir.addressof @vero_vtable_{index} : {PTR}"),
        );
        let fat = self.zero(layout::ERASED);
        let fat = self.insert(&fat, 0, &data);
        Some(self.insert(&fat, 1, &table))
    }

    pub(super) fn indirect_callback(
        &mut self,
        value: &Value,
        ty: &Type,
        args: &[Value],
        ret: &str,
    ) -> Value {
        if ty.boxed_callable().is_some() {
            let (data, function) = self.vtable_slot(value, 1);
            let mut operands = vec![data];
            operands.extend_from_slice(args);
            self.emit_call(&function.name, "!llvm.ptr, ", &operands, ret)
        } else {
            self.emit_call(&value.name, "!llvm.ptr, ", args, ret)
        }
    }

    fn vtable_slot(&mut self, fat: &Value, slot: usize) -> (Value, Value) {
        let data = self.extract(fat, 0, PTR);
        let table = self.extract(fat, 1, PTR);
        let slot = self.gep(&table, PTR, &slot.to_string(), "");
        (data, self.load(&slot, PTR))
    }

    pub(super) fn dyn_call(
        &mut self,
        slot: usize,
        params: &[CheckedParam],
        args: &'p [CheckedArgument],
        ty: &Type,
        strip_never_error: bool,
    ) -> Option<Value> {
        // Borrowing a temporary Box materializes its owner until the end of
        // the full expression. Only the payload pointer goes to the slot.
        let (mut operands, owners) = self.prepare_arguments(params, args)?;
        let fat = if indirect(&params[0]) {
            self.load(&operands[0], layout::ERASED)
        } else {
            operands[0].clone()
        };
        let (data, function) = self.vtable_slot(&fat, slot);
        operands[0] = data;
        for owner in owners {
            self.relinquish(owner);
        }
        let ret = match ty {
            Type::Result { ok, err } if strip_never_error && **err == Type::Never => ok,
            _ => ty,
        };
        let result = self.emit_call(&function.name, "!llvm.ptr, ", &operands, &self.ty(ret));
        let result = self.call_result(result, ret)?;
        Some(if ret != ty {
            self.sum(ty, VariantId::Ok, &[(0, result)])
        } else {
            result
        })
    }
}
