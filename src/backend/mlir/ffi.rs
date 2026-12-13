//! Lower checked raw operations and the hosted C ABI. Clang classifies C
//! aggregates and narrow scalars (including extension attributes); those calls
//! use a generated, pointer-only adapter at the MLIR boundary.

use super::*;
use crate::checked::{CallableSignature, CheckedFunction, RawOp};

#[derive(Default)]
pub(super) struct Foreign {
    pub(super) declarations: BTreeMap<String, String>,
    calls: BTreeSet<FnId>,
    addresses: BTreeSet<FnId>,
    indirect: BTreeMap<CallableSignature, usize>,
    source: CSource,
}

impl Foreign {
    fn declare(&mut self, symbol: &str, params: &[String], result: &str) {
        self.declarations.entry(symbol.into()).or_insert_with(|| {
            let ret = abi_type(result).map_or(String::new(), |ty| format!(" -> {ty}"));
            format!("  llvm.func @{symbol}({}){ret}\n", params.join(", "))
        });
    }

    fn declare_bridge(&mut self, symbol: &str, operands: usize) {
        self.declare(symbol, &vec!["!llvm.ptr".into(); operands], UNIT);
    }

    pub(super) fn c_source(self) -> String {
        let CSource { types, code, .. } = self.source;
        if code.is_empty() {
            return String::new();
        }
        format!(
            "#include <stdint.h>\n#ifdef __APPLE__\n#define VERO_SYMBOL(name) \"_\" name\n#else\n#define VERO_SYMBOL(name) name\n#endif\n{types}\n{code}"
        )
    }
}

fn direct_type(ty: &Type) -> bool {
    matches!(
        ty,
        Type::Void
            | Type::Int
            | Type::UInt
            | Type::I32
            | Type::U32
            | Type::I64
            | Type::U64
            | Type::F32
            | Type::F64
            | Type::RawPtr(..)
            | Type::FnPointer(_)
    )
}

fn direct_c(params: &[CheckedParam], result: &Type) -> bool {
    direct_type(result) && params.iter().all(|p| direct_type(&p.ty))
}

#[derive(Default)]
struct CSource {
    types: String,
    code: String,
    structs: BTreeMap<crate::checked::StructId, bool>,
    pointers: BTreeMap<CallableSignature, usize>,
    symbols: BTreeSet<String>,
}

fn arguments(count: usize, mut arg: impl FnMut(usize) -> String) -> String {
    if count == 0 {
        "void".into()
    } else {
        (0..count).map(&mut arg).collect::<Vec<_>>().join(", ")
    }
}

impl CSource {
    fn ty(&mut self, program: &CheckedProgram, ty: &Type) -> String {
        match ty {
            Type::Void | Type::CVoid => "void".into(),
            Type::Bool => "_Bool".into(),
            Type::I8 => "int8_t".into(),
            Type::U8 => "uint8_t".into(),
            Type::I16 => "int16_t".into(),
            Type::U16 => "uint16_t".into(),
            Type::I32 => "int32_t".into(),
            Type::U32 => "uint32_t".into(),
            Type::I64 => "int64_t".into(),
            Type::U64 => "uint64_t".into(),
            Type::Int => "intptr_t".into(),
            Type::UInt => "uintptr_t".into(),
            Type::F32 => "float".into(),
            Type::F64 => "double".into(),
            // Compatible pointee layout was already verified by the checker;
            // the C adapter only transports the native address representation.
            Type::RawPtr(mutable, _) => if *mutable { "void *" } else { "void const *" }.into(),
            Type::Struct(id, _) => {
                let tag = self.struct_tag(*id);
                if !self.structs.insert(*id, true).unwrap() {
                    let mut fields = String::new();
                    for (i, field) in program.structs[id.0].fields.iter().enumerate() {
                        let ty = self.ty(program, &field.ty);
                        writeln!(fields, "  {ty} f{i};").unwrap();
                    }
                    let repr = layout::of(program, ty);
                    writeln!(self.types, "{tag} {{\n{fields}}};\n_Static_assert(sizeof({tag}) == {} && _Alignof({tag}) == {}, \"C layout mismatch\");", repr.size, repr.align).unwrap();
                }
                tag
            }
            Type::FnPointer(sig) => {
                let index = if let Some(&index) = self.pointers.get(sig) {
                    index
                } else {
                    let index = self.pointers.len();
                    self.pointers.insert(*sig.clone(), index);
                    let result = self.ty(program, &sig.result);
                    let args = arguments(sig.params.len(), |i| self.ty(program, &sig.params[i].1));
                    writeln!(self.types, "typedef {result} (*vero_c_fn{index})({args});").unwrap();
                    index
                };
                format!("vero_c_fn{index}")
            }
            _ => unreachable!("validated C ABI type: {ty:?}"),
        }
    }

    fn struct_tag(&mut self, id: crate::checked::StructId) -> String {
        let tag = format!("struct vero_c_s{}", id.0);
        if let std::collections::btree_map::Entry::Vacant(entry) = self.structs.entry(id) {
            writeln!(self.types, "{tag};").unwrap();
            entry.insert(false);
        }
        tag
    }

    fn symbol(&mut self, name: &str, params: &[String], result: &str) -> String {
        let alias = format!("vero_c_symbol_{name}");
        if self.symbols.insert(name.to_owned()) {
            let args = arguments(params.len(), |i| params[i].clone());
            writeln!(self.code, "extern __attribute__((visibility(\"default\"))) {result} {alias}({args}) __asm__(VERO_SYMBOL(\"{name}\"));").unwrap();
        }
        alias
    }

    fn function_types(
        &mut self,
        program: &CheckedProgram,
        f: &CheckedFunction,
    ) -> (Vec<String>, String) {
        let params = f.params.iter().map(|p| self.ty(program, &p.ty)).collect();
        let result = self.ty(program, &f.return_ty);
        (params, result)
    }

    fn call_bridge(
        &mut self,
        bridge: &str,
        target: &str,
        params: &[String],
        result: &str,
        indirect_type: Option<&str>,
    ) {
        let mut formals = Vec::new();
        if let Some(ty) = indirect_type {
            formals.push(format!("{ty} target"));
        }
        if result != "void" {
            formals.push("void *out".into());
        }
        for i in 0..params.len() {
            formals.push(format!("void const *p{i}"));
        }
        let formals = arguments(formals.len(), |i| formals[i].clone());
        writeln!(self.code, "void {bridge}({formals}) {{").unwrap();
        for (i, ty) in params.iter().enumerate() {
            writeln!(
                self.code,
                "  {ty} a{i}; __builtin_memcpy(&a{i}, p{i}, sizeof(a{i}));"
            )
            .unwrap();
        }
        let operands = (0..params.len())
            .map(|i| format!("a{i}"))
            .collect::<Vec<_>>()
            .join(", ");
        if result == "void" {
            writeln!(self.code, "  {target}({operands});\n}}").unwrap();
        } else {
            writeln!(self.code, "  {result} value = {target}({operands});\n  __builtin_memcpy(out, &value, sizeof(value));\n}}").unwrap();
        }
    }
}

impl<'p> Module<'p> {
    pub(super) fn export_c(&mut self, id: FnId) {
        let f = &self.program.functions[id.0];
        let body = format!("__vero_c_body_{}", id.0);
        let mut emit = Function::new(self, Type::Void);
        let outputs = usize::from(f.return_ty != Type::Void);
        let mut operands = Vec::new();
        for (i, param) in f.params.iter().enumerate() {
            let ptr = Value {
                name: format!("%arg{}", i + outputs),
                ir: "!llvm.ptr".into(),
            };
            operands.push(if indirect(param) {
                ptr
            } else {
                emit.load(&ptr, &emit.ty(&param.ty))
            });
        }
        let result = emit.call(
            &format!("vero_fn_{}", id.0),
            &operands,
            &emit.ty(&f.return_ty),
        );
        if outputs != 0 {
            emit.store(
                &Value {
                    name: "%arg0".into(),
                    ir: "!llvm.ptr".into(),
                },
                &result,
            );
        }
        let unit = emit.unit();
        emit.ret(&unit);
        let arity = outputs + f.params.len();
        let formals = (0..arity)
            .map(|i| format!("%arg{i}: !llvm.ptr"))
            .collect::<Vec<_>>()
            .join(", ");
        emit.finish_abi(&format!("@{body}"), &formals);

        let c = &mut self.ffi.source;
        let (params, result) = c.function_types(self.program, f);
        let alias = c.symbol(&f.name, &params, &result);
        let formals = arguments(params.len(), |i| format!("{} p{i}", params[i]));
        let abi = arguments(arity, |_| "void *".into());
        writeln!(
            c.code,
            "extern void {body}({abi});\n{result} {alias}({formals}) {{"
        )
        .unwrap();
        let mut args = Vec::new();
        if outputs != 0 {
            writeln!(c.code, "  {result} result;").unwrap();
            args.push("&result".into());
        }
        args.extend((0..params.len()).map(|i| format!("&p{i}")));
        writeln!(c.code, "  {body}({});", args.join(", ")).unwrap();
        if outputs != 0 {
            c.code.push_str("  return result;\n");
        }
        c.code.push_str("}\n");
    }
}

impl<'p> Function<'_, 'p> {
    pub(super) fn c_function_call(
        &mut self,
        id: FnId,
        args: &'p [CheckedArgument],
    ) -> Option<Value> {
        let program = self.module.program;
        let f = &program.functions[id.0];
        if direct_c(&f.params, &f.return_ty) {
            self.c_declare(f);
            let (operands, _) = self.prepare_arguments(&f.params, args)?;
            return Some(self.call(&f.name, &operands, &self.ty(&f.return_ty)));
        }
        let symbol = format!("__vero_c_call_{}", id.0);
        let foreign = &mut self.module.ffi;
        if foreign.calls.insert(id) {
            let c = &mut foreign.source;
            let (params, result) = c.function_types(program, f);
            let target = c.symbol(&f.name, &params, &result);
            c.call_bridge(&symbol, &target, &params, &result, None);
            foreign.declare_bridge(&symbol, args.len() + usize::from(f.return_ty != Type::Void));
        }
        self.c_bridge_call(&symbol, None, args, &f.return_ty)
    }

    fn c_declare(&mut self, f: &CheckedFunction) {
        let params = f.params.iter().map(|p| self.ty(&p.ty)).collect::<Vec<_>>();
        let result = self.ty(&f.return_ty);
        self.module.ffi.declare(&f.name, &params, &result);
    }

    pub(super) fn function_address(&mut self, id: FnId) -> Value {
        let program = self.module.program;
        let f = &program.functions[id.0];
        let c_abi = f.boundary.abi() == crate::checked::CallableAbi::C;
        if !c_abi || direct_c(&f.params, &f.return_ty) {
            let symbol = if c_abi {
                self.c_declare(f);
                f.name.clone()
            } else {
                format!("vero_fn_{}", id.0)
            };
            return self.value(
                "!llvm.ptr",
                format_args!("llvm.mlir.addressof @{symbol} : !llvm.ptr"),
            );
        }
        let bridge = format!("__vero_c_address_{}", id.0);
        let foreign = &mut self.module.ffi;
        if foreign.addresses.insert(id) {
            let c = &mut foreign.source;
            let (params, result) = c.function_types(program, f);
            let target = c.symbol(&f.name, &params, &result);
            writeln!(c.code, "typedef {result} (*{bridge}_fn)({});\n{bridge}_fn {bridge}(void) {{ return &{target}; }}", arguments(params.len(), |i| params[i].clone())).unwrap();
            foreign.declare(&bridge, &[], "!llvm.ptr");
        }
        self.call(&bridge, &[], "!llvm.ptr")
    }

    pub(super) fn c_pointer_call(
        &mut self,
        pointer: Value,
        signature: &CallableSignature,
        args: &'p [CheckedArgument],
    ) -> Option<Value> {
        let program = self.module.program;
        let foreign = &mut self.module.ffi;
        let i = foreign.indirect.len();
        let symbol = match foreign.indirect.entry(signature.clone()) {
            std::collections::btree_map::Entry::Occupied(entry) => {
                format!("__vero_c_invoke_{}", entry.get())
            }
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(i);
                let symbol = format!("__vero_c_invoke_{i}");
                let c = &mut foreign.source;
                let ptr = c.ty(program, &Type::FnPointer(Box::new(signature.clone())));
                let params = signature
                    .params
                    .iter()
                    .map(|(_, ty)| c.ty(program, ty))
                    .collect::<Vec<_>>();
                let result = c.ty(program, &signature.result);
                c.call_bridge(&symbol, "target", &params, &result, Some(&ptr));
                foreign.declare_bridge(
                    &symbol,
                    1 + args.len() + usize::from(signature.result != Type::Void),
                );
                symbol
            }
        };
        self.c_bridge_call(&symbol, Some(pointer), args, &signature.result)
    }

    fn c_bridge_call(
        &mut self,
        symbol: &str,
        pointer: Option<Value>,
        args: &'p [CheckedArgument],
        ty: &Type,
    ) -> Option<Value> {
        let result = (*ty != Type::Void).then(|| self.slot(&self.ty(ty)));
        let mut ordered = Vec::new();
        for arg in args {
            ordered.push((arg.parameter, self.address(&arg.value)?));
        }
        ordered.sort_unstable_by_key(|(index, _)| *index);
        let operands = pointer
            .into_iter()
            .chain(result.iter().cloned())
            .chain(ordered.into_iter().map(|(_, value)| value))
            .collect::<Vec<_>>();
        let unit = self.call(symbol, &operands, UNIT);
        Some(result.map_or(unit, |slot| self.load(&slot, &self.ty(ty))))
    }

    pub(super) fn raw_operation(
        &mut self,
        op: &RawOp,
        args: &'p [CheckedArgument],
        ty: &Type,
    ) -> Option<Value> {
        self.uses_unsafe = true;
        if *op == RawOp::Null {
            return Some(self.zero("!llvm.ptr"));
        }
        if matches!(op, RawOp::FromRawParts | RawOp::FromStaticRawParts) {
            let mut values = [None, None];
            let first = usize::from(*op == RawOp::FromRawParts);
            for arg in args {
                if arg.parameter < first {
                    // The descriptor is not used, but evaluating the owner is observable,
                    // and an rvalue owner still has its checked temporary lifetime.
                    self.address(&arg.value)?;
                } else {
                    values[arg.parameter - first] = Some(self.expr(&arg.value)?);
                }
            }
            let [Some(ptr), Some(len)] = values else {
                unreachable!()
            };
            return Some(self.view(&ptr, &len));
        }
        let ptr = self.expr(&args[0].value)?;
        Some(match op {
            RawOp::IsNull => {
                let null = self.zero("!llvm.ptr");
                self.icmp("eq", &ptr, &null)
            }
            RawOp::Cast => ptr,
            RawOp::SpanAddress => self.extract(&ptr, 0, "!llvm.ptr"),
            RawOp::Read => self.load(&ptr, &self.ty(ty)),
            RawOp::ReadVolatile => self.load_volatile(&ptr, &self.ty(ty)),
            RawOp::WriteVolatile => {
                let value = self.expr(&args[1].value)?;
                self.store_volatile(&ptr, &value);
                self.unit()
            }
            RawOp::WriteInit | RawOp::WriteReplace => {
                let value = self.expr(&args[1].value)?;
                let old = if *op == RawOp::WriteReplace {
                    self.load(&ptr, &self.ty(ty))
                } else {
                    self.unit()
                };
                self.store(&ptr, &value);
                old
            }
            RawOp::Offset(elem) => {
                let count = self.expr(&args[1].value)?;
                self.element_ptr(&ptr, &self.ty(elem), &count)
            }
            RawOp::Null | RawOp::FromRawParts | RawOp::FromStaticRawParts => unreachable!(),
        })
    }
}
