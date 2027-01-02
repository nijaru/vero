//! Typed LLVM 23 IR representation and deterministic textual `.ll` emitter.
//!
//! Emits standard LLVM 23 IR directly using opaque pointers (`ptr`), typed
//! instructions, and explicit `phi` nodes.

use std::collections::BTreeMap;
use std::fmt::{self, Write};

/// LLVM 23 on Darwin arm64 can mix GlobalISel and SelectionDAG within
/// one object. They disagree on stack slots for narrow aggregate fields
/// (e.g. four bytes vs four words for `[4 x i8]`). Pass a snapshot by
/// address instead. This changes neither the storage layout nor the
/// language's parameter intent. C aggregate bridges already use pointers.
#[derive(Clone, Copy, Debug)]
struct ArgumentAbi {
    darwin_arm64: bool,
}

impl ArgumentAbi {
    fn for_target(triple: &str) -> Self {
        let (arch, os) = triple.split_once('-').unwrap_or_default();
        Self {
            darwin_arm64: matches!(arch, "arm64" | "aarch64") && os.starts_with("apple-"),
        }
    }

    fn indirect(self, ty: &LlvmType) -> bool {
        self.darwin_arm64
            && matches!(ty, LlvmType::Array(..) | LlvmType::Struct(_))
            && ty.contains_narrow_int()
    }
}

/// Typed LLVM 23 IR type.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LlvmType {
    Void,
    Int(u32),
    Float,
    Double,
    Ptr,
    Array(u64, Box<LlvmType>),
    /// Packed SSA only. Vero memory and call boundaries use arrays.
    Vector(u64, Box<LlvmType>),
    Struct(Vec<LlvmType>),
}

impl LlvmType {
    pub const I1: Self = Self::Int(1);
    pub const I8: Self = Self::Int(8);
    pub const I16: Self = Self::Int(16);
    pub const I32: Self = Self::Int(32);
    pub const I64: Self = Self::Int(64);

    fn contains_narrow_int(&self) -> bool {
        match self {
            Self::Int(n) => *n < 32,
            Self::Array(n, elem) => *n != 0 && elem.contains_narrow_int(),
            Self::Struct(fields) => fields.iter().any(Self::contains_narrow_int),
            _ => false,
        }
    }

    fn predicate(&self) -> Self {
        match self {
            Self::Vector(n, _) => Self::Vector(*n, Box::new(Self::I1)),
            _ => Self::I1,
        }
    }

    pub fn is_void(&self) -> bool {
        matches!(self, Self::Void)
    }

    pub fn is_zero_sized_struct(&self) -> bool {
        matches!(self, Self::Struct(fields) if fields.is_empty())
    }

    /// Whether this type occupies an ABI parameter/return slot.
    pub fn has_abi_slot(&self) -> bool {
        !self.is_void() && !self.is_zero_sized_struct()
    }
}

impl fmt::Display for LlvmType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Void => f.write_str("void"),
            Self::Int(bits) => write!(f, "i{bits}"),
            Self::Float => f.write_str("float"),
            Self::Double => f.write_str("double"),
            Self::Ptr => f.write_str("ptr"),
            Self::Array(len, elem) => write!(f, "[{len} x {elem}]"),
            Self::Vector(len, elem) => write!(f, "<{len} x {elem}>"),
            Self::Struct(fields) => {
                f.write_str("{ ")?;
                for (i, field) in fields.iter().enumerate() {
                    if i > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{field}")?;
                }
                if fields.is_empty() {
                    f.write_str("}")
                } else {
                    f.write_str(" }")
                }
            }
        }
    }
}

/// Typed SSA value or constant operand in LLVM IR.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LlvmVal {
    pub ty: LlvmType,
    pub repr: String,
}

impl LlvmVal {
    pub fn local(ty: LlvmType, name: impl Into<String>) -> Self {
        Self {
            ty,
            repr: name.into(),
        }
    }

    pub fn int(bits: u32, value: i128) -> Self {
        Self {
            ty: LlvmType::Int(bits),
            repr: value.to_string(),
        }
    }

    pub fn bool(value: bool) -> Self {
        Self {
            ty: LlvmType::I1,
            repr: if value { "true".into() } else { "false".into() },
        }
    }

    pub fn float_f32(value: f32) -> Self {
        // LLVM IR hex float syntax uses IEEE-754 double bit representation.
        let bits = (value as f64).to_bits();
        Self {
            ty: LlvmType::Float,
            repr: format!("0x{bits:016X}"),
        }
    }

    pub fn float_f64(value: f64) -> Self {
        let bits = value.to_bits();
        Self {
            ty: LlvmType::Double,
            repr: format!("0x{bits:016X}"),
        }
    }

    pub fn null_ptr() -> Self {
        Self {
            ty: LlvmType::Ptr,
            repr: "null".into(),
        }
    }

    pub fn zero(ty: LlvmType) -> Self {
        let repr = match &ty {
            LlvmType::Ptr => "null".into(),
            LlvmType::Int(1) => "false".into(),
            LlvmType::Int(_) => "0".into(),
            LlvmType::Float | LlvmType::Double => "0.0".into(),
            _ => "zeroinitializer".into(),
        };
        Self { ty, repr }
    }

    pub fn undef(ty: LlvmType) -> Self {
        Self {
            ty,
            repr: "poison".into(),
        }
    }

    pub fn global_sym(name: impl Into<String>) -> Self {
        Self {
            ty: LlvmType::Ptr,
            repr: format!("@{}", name.into()),
        }
    }
}

#[derive(Clone, Debug)]
pub struct LlvmParam {
    pub name: String,
    pub ty: LlvmType,
    pub noalias: bool,
}

#[derive(Clone, Debug)]
pub struct LlvmDecl {
    pub name: String,
    pub ret: LlvmType,
    pub params: Vec<LlvmType>,
    pub attrs: &'static str,
}

#[derive(Clone, Debug)]
pub struct LlvmPhi {
    pub result: String,
    pub ty: LlvmType,
    pub incoming: Vec<(String, String)>, // (value_repr, pred_label)
}

#[derive(Clone, Debug)]
pub struct LlvmBlock {
    pub label: String,
    pub phis: Vec<LlvmPhi>,
    pub insts: Vec<String>,
    pub terminator: Option<String>,
}

impl LlvmBlock {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            phis: Vec::new(),
            insts: Vec::new(),
            terminator: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct LlvmFunction {
    pub attrs: &'static str,
    pub linkage: &'static str,
    pub name: String,
    pub ret: LlvmType,
    pub params: Vec<LlvmParam>,
    pub allocas: Vec<String>,
    pub blocks: Vec<LlvmBlock>,
    next_tmp: usize,
    abi: ArgumentAbi,
}

impl LlvmFunction {
    pub fn fresh(&mut self, prefix: &str) -> String {
        let id = self.next_tmp;
        self.next_tmp += 1;
        format!("%{prefix}{id}")
    }

    pub fn add_fresh_block(&mut self, prefix: &str) -> usize {
        let name = self.fresh(prefix);
        self.add_block(name.trim_start_matches('%'))
    }

    pub fn add_block(&mut self, label: impl Into<String>) -> usize {
        let idx = self.blocks.len();
        self.blocks.push(LlvmBlock::new(label));
        idx
    }

    pub(super) fn clear_noalias(&mut self) {
        for p in &mut self.params {
            p.noalias = false;
        }
    }
    /// Emit an entry-block stack allocation so it dominates the entire function.
    pub fn alloca(&mut self, ty: &LlvmType) -> LlvmVal {
        let name = self.fresh("slot");
        self.allocas.push(format!("  {name} = alloca {ty}"));
        LlvmVal::local(LlvmType::Ptr, name)
    }

    pub fn emit_raw(&mut self, block: usize, line: impl Into<String>) {
        self.blocks[block].insts.push(format!("  {}", line.into()));
    }

    pub fn load(&mut self, block: usize, ptr: &LlvmVal, ty: LlvmType) -> LlvmVal {
        if !ty.has_abi_slot() {
            return LlvmVal::zero(ty);
        }
        let res = self.fresh("ld");
        self.emit_raw(block, format!("{res} = load {ty}, ptr {}", ptr.repr));
        LlvmVal::local(ty, res)
    }

    pub fn store(&mut self, block: usize, val: &LlvmVal, ptr: &LlvmVal) {
        if !val.ty.has_abi_slot() {
            return;
        }
        self.emit_raw(
            block,
            format!("store {} {}, ptr {}", val.ty, val.repr, ptr.repr),
        );
    }

    pub fn gep_struct_field(
        &mut self,
        block: usize,
        struct_ty: &LlvmType,
        ptr: &LlvmVal,
        field: usize,
    ) -> LlvmVal {
        let res = self.fresh("gep");
        self.emit_raw(
            block,
            format!(
                "{res} = getelementptr inbounds {struct_ty}, ptr {}, i32 0, i32 {field}",
                ptr.repr
            ),
        );
        LlvmVal::local(LlvmType::Ptr, res)
    }

    pub fn gep_elem(
        &mut self,
        block: usize,
        elem_ty: &LlvmType,
        ptr: &LlvmVal,
        index: &LlvmVal,
    ) -> LlvmVal {
        let res = self.fresh("elem");
        self.emit_raw(
            block,
            format!(
                "{res} = getelementptr inbounds {elem_ty}, ptr {}, {} {}",
                ptr.repr, index.ty, index.repr
            ),
        );
        LlvmVal::local(LlvmType::Ptr, res)
    }

    pub fn extractvalue(
        &mut self,
        block: usize,
        agg: &LlvmVal,
        idx: usize,
        field_ty: LlvmType,
    ) -> LlvmVal {
        let res = self.fresh("ext");
        self.emit_raw(
            block,
            format!("{res} = extractvalue {} {}, {idx}", agg.ty, agg.repr),
        );
        LlvmVal::local(field_ty, res)
    }

    pub fn insertvalue(
        &mut self,
        block: usize,
        agg: &LlvmVal,
        val: &LlvmVal,
        idx: usize,
    ) -> LlvmVal {
        let res = self.fresh("ins");
        self.emit_raw(
            block,
            format!(
                "{res} = insertvalue {} {}, {} {}, {idx}",
                agg.ty, agg.repr, val.ty, val.repr
            ),
        );
        LlvmVal::local(agg.ty.clone(), res)
    }

    pub fn binop(&mut self, block: usize, op: &str, lhs: &LlvmVal, rhs: &LlvmVal) -> LlvmVal {
        let res = self.fresh("v");
        self.emit_raw(
            block,
            format!("{res} = {op} {} {}, {}", lhs.ty, lhs.repr, rhs.repr),
        );
        LlvmVal::local(lhs.ty.clone(), res)
    }

    pub fn icmp(&mut self, block: usize, pred: &str, lhs: &LlvmVal, rhs: &LlvmVal) -> LlvmVal {
        let res = self.fresh("cmp");
        self.emit_raw(
            block,
            format!("{res} = icmp {pred} {} {}, {}", lhs.ty, lhs.repr, rhs.repr),
        );
        LlvmVal::local(lhs.ty.predicate(), res)
    }

    pub fn fcmp(&mut self, block: usize, pred: &str, lhs: &LlvmVal, rhs: &LlvmVal) -> LlvmVal {
        let res = self.fresh("fcmp");
        self.emit_raw(
            block,
            format!("{res} = fcmp {pred} {} {}, {}", lhs.ty, lhs.repr, rhs.repr),
        );
        LlvmVal::local(lhs.ty.predicate(), res)
    }

    pub fn select(&mut self, block: usize, cond: &LlvmVal, yes: &LlvmVal, no: &LlvmVal) -> LlvmVal {
        let res = self.fresh("sel");
        self.emit_raw(
            block,
            format!(
                "{res} = select {} {}, {} {}, {} {}",
                cond.ty, cond.repr, yes.ty, yes.repr, no.ty, no.repr
            ),
        );
        LlvmVal::local(yes.ty.clone(), res)
    }

    pub fn cast(&mut self, block: usize, op: &str, val: &LlvmVal, to: LlvmType) -> LlvmVal {
        let res = self.fresh("cast");
        self.emit_raw(
            block,
            format!("{res} = {op} {} {} to {to}", val.ty, val.repr),
        );
        LlvmVal::local(to, res)
    }

    pub fn call(&mut self, block: usize, callee: &str, args: &[LlvmVal], ret: LlvmType) -> LlvmVal {
        let formatted_args: Vec<String> = args
            .iter()
            .filter(|a| a.ty.has_abi_slot())
            .map(|a| {
                if self.abi.indirect(&a.ty) {
                    let slot = self.alloca(&a.ty);
                    self.store(block, a, &slot);
                    format!("ptr {}", slot.repr)
                } else {
                    format!("{} {}", a.ty, a.repr)
                }
            })
            .collect();
        if ret.has_abi_slot() {
            let res = self.fresh("call");
            self.emit_raw(
                block,
                format!("{res} = call {ret} {callee}({})", formatted_args.join(", ")),
            );
            LlvmVal::local(ret, res)
        } else {
            self.emit_raw(
                block,
                format!("call void {callee}({})", formatted_args.join(", ")),
            );
            LlvmVal::zero(LlvmType::Void)
        }
    }

    pub fn set_term(&mut self, block: usize, term: impl Into<String>) {
        self.blocks[block].terminator = Some(format!("  {}", term.into()));
    }

    pub fn br(&mut self, block: usize, target_label: &str) {
        self.set_term(block, format!("br label %{target_label}"));
    }

    pub fn cond_br(&mut self, block: usize, cond: &LlvmVal, yes_label: &str, no_label: &str) {
        self.set_term(
            block,
            format!("br i1 {}, label %{yes_label}, label %{no_label}", cond.repr),
        );
    }

    pub fn switch_i32(
        &mut self,
        block: usize,
        disc: &LlvmVal,
        default_label: &str,
        cases: &[(u32, String)],
    ) {
        let mut s = format!("switch i32 {}, label %{default_label} [", disc.repr);
        for (val, label) in cases {
            write!(s, " i32 {val}, label %{label}").unwrap();
        }
        s.push_str(" ]");
        self.set_term(block, s);
    }

    pub fn ret(&mut self, block: usize, val: Option<&LlvmVal>) {
        match val {
            Some(v) if v.ty.has_abi_slot() => {
                self.set_term(block, format!("ret {} {}", v.ty, v.repr));
            }
            _ => self.set_term(block, "ret void"),
        }
    }

    pub fn unreachable(&mut self, block: usize) {
        self.set_term(block, "unreachable");
    }

    fn render(&self, out: &mut String, nounwind: bool) {
        let ret = if self.ret.has_abi_slot() {
            self.ret.to_string()
        } else {
            "void".into()
        };
        let params: Vec<String> = self
            .params
            .iter()
            .filter(|p| p.ty.has_abi_slot())
            .map(|p| {
                if self.abi.indirect(&p.ty) {
                    format!("ptr captures(none) readonly {}.addr", p.name)
                } else if p.noalias {
                    format!("{} noalias {}", p.ty, p.name)
                } else {
                    format!("{} {}", p.ty, p.name)
                }
            })
            .collect();
        let linkage = if self.linkage.is_empty() {
            ""
        } else {
            self.linkage
        };
        writeln!(
            out,
            "define {linkage}{ret} @{}({}){}{} {{",
            self.name,
            params.join(", "),
            self.attrs,
            if nounwind { " nounwind" } else { "" }
        )
        .unwrap();

        for (idx, block) in self.blocks.iter().enumerate() {
            writeln!(out, "{}:", block.label).unwrap();
            for phi in &block.phis {
                if phi.incoming.is_empty() {
                    continue;
                }
                let pairs: Vec<String> = phi
                    .incoming
                    .iter()
                    .map(|(v, pred)| format!("[ {v}, %{pred} ]"))
                    .collect();
                writeln!(
                    out,
                    "  {} = phi {} {}",
                    phi.result,
                    phi.ty,
                    pairs.join(", ")
                )
                .unwrap();
            }
            if idx == 0 {
                for p in &self.params {
                    if self.abi.indirect(&p.ty) {
                        writeln!(out, "  {} = load {}, ptr {}.addr", p.name, p.ty, p.name).unwrap();
                    }
                }
                for alloca in &self.allocas {
                    writeln!(out, "{alloca}").unwrap();
                }
            }
            for inst in &block.insts {
                writeln!(out, "{inst}").unwrap();
            }
            match &block.terminator {
                Some(term) => writeln!(out, "{term}").unwrap(),
                None => writeln!(out, "  unreachable").unwrap(),
            }
        }
        writeln!(out, "}}\n").unwrap();
    }
}

/// Complete typed LLVM 23 module.
pub struct LlvmModule {
    abi: ArgumentAbi,
    pub triple: String,
    pub data_layout: String,
    globals: BTreeMap<Vec<u8>, String>,
    pub(super) external_tables: BTreeMap<usize, usize>,
    pub(super) export_tables: bool,
    pub(super) trap_table: Option<(String, Vec<usize>)>,
    pub(super) exported_trap_tables: Vec<(String, Vec<usize>)>,
    pub(super) pointer_tables: BTreeMap<String, Vec<String>>,
    pub(super) box_sentinels: std::collections::BTreeSet<u64>,
    decls: BTreeMap<String, LlvmDecl>,
    pub functions: Vec<LlvmFunction>,
}

impl LlvmModule {
    pub fn new(triple: impl Into<String>, data_layout: impl Into<String>) -> Self {
        let triple = triple.into();
        Self {
            abi: ArgumentAbi::for_target(&triple),
            triple,
            data_layout: data_layout.into(),
            globals: BTreeMap::new(),
            external_tables: Default::default(),
            export_tables: false,
            trap_table: None,
            exported_trap_tables: Vec::new(),
            pointer_tables: BTreeMap::new(),
            box_sentinels: Default::default(),
            decls: BTreeMap::new(),
            functions: Vec::new(),
        }
    }

    pub fn function(
        &self,
        linkage: &'static str,
        name: impl Into<String>,
        ret: LlvmType,
        params: Vec<LlvmParam>,
    ) -> LlvmFunction {
        LlvmFunction {
            abi: self.abi,
            attrs: "",
            linkage,
            name: name.into(),
            ret,
            params,
            allocas: Vec::new(),
            blocks: Vec::new(),
            next_tmp: 0,
        }
    }

    pub fn intern_bytes(&mut self, bytes: &[u8]) -> (LlvmVal, LlvmVal) {
        let len = bytes.len() as i128;
        if let Some(name) = self.globals.get(bytes) {
            return (LlvmVal::global_sym(name.clone()), LlvmVal::int(64, len));
        }
        let id = self.globals.len();
        let name = format!(".str.{id}");
        self.globals.insert(bytes.to_vec(), name.clone());
        (LlvmVal::global_sym(name), LlvmVal::int(64, len))
    }

    pub(super) fn freestanding(&self) -> bool {
        self.triple == crate::pkg::Target::AARCH64_NONE.triple
    }

    pub(super) fn imports(&self) -> impl Iterator<Item = &str> {
        self.decls
            .keys()
            .map(String::as_str)
            .filter(|name| !name.starts_with("llvm."))
    }

    pub(super) fn consumes_argv(&self) -> bool {
        self.decls
            .keys()
            .any(|symbol| super::super::consumes_argv(symbol))
    }

    pub(super) fn uses(&self, prefix: &str) -> bool {
        self.decls.keys().any(|name| name.starts_with(prefix))
    }

    pub fn declare(
        &mut self,
        name: impl Into<String>,
        ret: LlvmType,
        params: Vec<LlvmType>,
        attrs: &'static str,
    ) {
        let name = name.into();
        if let Some(previous) = self.decls.get(&name) {
            assert_eq!(previous.ret, ret, "conflicting return type for {name}");
            assert_eq!(previous.params, params, "conflicting parameters for {name}");
            return;
        }
        self.decls.insert(
            name.clone(),
            LlvmDecl {
                name,
                ret,
                params,
                attrs,
            },
        );
    }

    /// A declaration view keeps the artifact's globals, types and symbol names.
    /// Replace other bodies with prototypes so references remain valid LLVM.
    pub(super) fn select_definitions(&mut self, names: &std::collections::BTreeSet<String>) {
        for f in std::mem::take(&mut self.functions) {
            if names.contains(&f.name) && f.linkage != "available_externally " {
                self.functions.push(f);
            } else {
                self.declare(
                    f.name,
                    f.ret,
                    f.params.into_iter().map(|p| p.ty).collect(),
                    "",
                );
            }
        }
    }

    pub fn push_function(&mut self, func: LlvmFunction) {
        self.functions.push(func);
    }

    pub fn render(&self) -> String {
        let mut out = String::new();
        writeln!(out, "; Vero Direct LLVM 23 IR").unwrap();
        if !self.data_layout.is_empty() {
            writeln!(out, "target datalayout = \"{}\"", self.data_layout).unwrap();
        }
        if !self.triple.is_empty() {
            writeln!(out, "target triple = \"{}\"", self.triple).unwrap();
        }
        out.push('\n');

        for align in &self.box_sentinels {
            writeln!(out, "@box_zst_{align} = private global i8 0, align {align}").unwrap();
        }
        if let Some((name, sites)) = &self.trap_table
            && !sites.is_empty()
        {
            writeln!(
                out,
                "@{name} = external hidden constant [{} x i64]",
                sites.len()
            )
            .unwrap();
        }
        for (name, values) in &self.exported_trap_tables {
            write!(out, "@{name} = hidden constant [{} x i64] [", values.len()).unwrap();
            for (i, value) in values.iter().enumerate() {
                if i != 0 {
                    out.push_str(", ");
                }
                write!(out, "i64 {value}").unwrap();
            }
            out.push_str("]\n");
        }
        for (index, len) in &self.external_tables {
            writeln!(
                out,
                "@vero_vtable_{index} = external constant [{len} x ptr]"
            )
            .unwrap();
        }
        let linkage = if self.export_tables { "" } else { "internal " };
        for (name, symbols) in &self.pointer_tables {
            let slots = symbols
                .iter()
                .map(|s| format!("ptr @{s}"))
                .collect::<Vec<_>>()
                .join(", ");
            writeln!(
                out,
                "@{name} = {linkage}constant [{} x ptr] [{slots}]",
                symbols.len()
            )
            .unwrap();
        }
        // Emit string/byte globals in deterministic sorted order.
        let mut by_name: Vec<(&String, &Vec<u8>)> =
            self.globals.iter().map(|(b, n)| (n, b)).collect();
        by_name.sort_by_key(|(n, _)| *n);
        for (name, bytes) in by_name {
            let mut escaped = String::with_capacity(bytes.len() * 2);
            for &b in bytes {
                if (0x20..=0x7e).contains(&b) && b != b'"' && b != b'\\' {
                    escaped.push(b as char);
                } else {
                    write!(escaped, "\\{b:02X}").unwrap();
                }
            }
            writeln!(
                out,
                "@{name} = private unnamed_addr constant [{} x i8] c\"{escaped}\", align 1",
                bytes.len()
            )
            .unwrap();
        }
        if !self.globals.is_empty() {
            out.push('\n');
        }

        for decl in self.decls.values() {
            let ret = if decl.ret.has_abi_slot() {
                decl.ret.to_string()
            } else {
                "void".into()
            };
            let params: Vec<String> = decl
                .params
                .iter()
                .filter(|p| p.has_abi_slot())
                .map(|ty| {
                    if self.abi.indirect(ty) {
                        "ptr".into()
                    } else {
                        ty.to_string()
                    }
                })
                .collect();
            let attrs = if decl.attrs.is_empty() {
                String::new()
            } else {
                format!(" {}", decl.attrs)
            };
            writeln!(
                out,
                "declare {ret} @{}({}){attrs}",
                decl.name,
                params.join(", ")
            )
            .unwrap();
        }
        if !self.decls.is_empty() {
            out.push('\n');
        }

        for func in &self.functions {
            func.render(&mut out, self.freestanding());
        }
        out
    }
}
