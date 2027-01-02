//! C-side bridge declarations and definitions.
use super::*;
impl Foreign {
    pub(in super::super) fn c_source(self) -> String {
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

pub(in crate::backend) fn direct_c(params: &[CheckedParam], result: &Type) -> bool {
    direct_type(result) && params.iter().all(|p| direct_type(&p.ty))
}

#[derive(Default)]
pub(super) struct CSource {
    types: String,
    pub(super) code: String,
    structs: BTreeMap<crate::checked::StructId, bool>,
    pointers: BTreeMap<CallableSignature, usize>,
    symbols: BTreeSet<String>,
}

pub(super) fn arguments(count: usize, mut arg: impl FnMut(usize) -> String) -> String {
    if count == 0 {
        "void".into()
    } else {
        (0..count).map(&mut arg).collect::<Vec<_>>().join(", ")
    }
}

impl CSource {
    pub(super) fn ty(&mut self, program: &CheckedProgram, ty: &Type) -> String {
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
                    let repr = layout_of(program, ty);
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

    pub(super) fn struct_tag(&mut self, id: crate::checked::StructId) -> String {
        let tag = format!("struct vero_c_s{}", id.0);
        if let std::collections::btree_map::Entry::Vacant(entry) = self.structs.entry(id) {
            writeln!(self.types, "{tag};").unwrap();
            entry.insert(false);
        }
        tag
    }

    pub(super) fn symbol(&mut self, name: &str, params: &[String], result: &str) -> String {
        let alias = format!("vero_c_symbol_{name}");
        if self.symbols.insert(name.to_owned()) {
            let args = arguments(params.len(), |i| params[i].clone());
            writeln!(self.code, "extern __attribute__((visibility(\"default\"))) {result} {alias}({args}) __asm__(VERO_SYMBOL(\"{name}\"));").unwrap();
        }
        alias
    }

    pub(super) fn function_types(
        &mut self,
        program: &CheckedProgram,
        f: &CheckedFunction,
    ) -> (Vec<String>, String) {
        let params = f.params.iter().map(|p| self.ty(program, &p.ty)).collect();
        let result = self.ty(program, &f.return_ty);
        (params, result)
    }

    pub(super) fn call_bridge(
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

impl CSource {
    pub(super) fn export(
        &mut self,
        program: &CheckedProgram,
        f: &CheckedFunction,
        body: &str,
        outputs: usize,
        arity: usize,
    ) {
        let c = self;
        let (params, result) = c.function_types(program, f);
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
