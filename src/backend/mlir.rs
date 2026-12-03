//! Complete checked-IR lowering to the LLVM dialect of MLIR.
//!
//! Every value has typed storage; owned products retain per-field cleanup flags.
//! Storage and flags dominate all blocks, including loop backedges. Regions are
//! interleaved in evaluation order, so an early exit unwinds pending operands,
//! nested lexical locals, enclosing operands, and finally parameters.
mod conversions;
mod declarations;
mod entry;
mod float_conversions;
mod layout;
mod matching;
mod numerics;
mod pointers;
#[cfg(test)]
mod tests;
mod views;

use crate::ast::{Binary, Unary};
use crate::ir::{
    Block, Builtin, Call, CheckedProgram, Expr, ExprKind, MatchTest, OperandStorage,
    PreparedOperand, Stmt, Tag, Ty,
    cleanup::Contents as DestructionContents,
    instances::{Instance, Instances},
};
use layout::Types;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
};

const PTR: &str = "!llvm.ptr";

pub(crate) fn emit(
    program: &CheckedProgram,
    sources: &[crate::source::Source],
    triple: &str,
    data_layout: &str,
) -> Result<String, String> {
    let instances = Instances::build(program)?;
    let mut module = Module {
        program,
        instances: &instances,
        sources,
        locations: std::collections::BTreeMap::new(),
        types: Types::checked(program, &instances)?,
        globals: String::new(),
        literals: 0,
        pointer_entries: BTreeSet::new(),
        variant_entries: BTreeMap::new(),
    };
    let mut functions = String::new();
    for (id, function) in instances.functions.iter().enumerate() {
        functions.push_str(&Emitter::source(&mut module, id, function));
    }
    functions.push_str(&Emitter::main(&mut module));
    // Preflight qualified every nominal and anonymous layout before emission.
    for id in 0..module.types.entries.len() {
        if program.needs_drop(&module.types.entries[id].ty) {
            functions.push_str(&Emitter::drop_function(&mut module, id));
        }
    }
    for ((tag, ty), id) in std::mem::take(&mut module.variant_entries) {
        functions.push_str(&Emitter::variant_entry(&mut module, id, tag, &ty));
    }
    for id in std::mem::take(&mut module.pointer_entries) {
        functions.push_str(&Emitter::pointer_entry(
            &mut module,
            id,
            &instances.functions[id],
        ));
    }
    Ok(format!(
        "{}module attributes {{ llvm.target_triple = {}, llvm.data_layout = {} }} {{\n{}{}{}\n}}\n",
        module.types.aliases(),
        quoted(triple.as_bytes()),
        quoted(data_layout.as_bytes()),
        RUNTIME,
        module.globals,
        functions
    ))
}

struct Module<'a> {
    program: &'a CheckedProgram,
    instances: &'a Instances,
    sources: &'a [crate::source::Source],
    locations: std::collections::BTreeMap<crate::source::Span, (String, usize)>,
    types: Types,
    globals: String,
    literals: usize,
    pointer_entries: BTreeSet<usize>,
    variant_entries: BTreeMap<(Tag, Ty), usize>,
}

impl Module<'_> {
    fn ty(&self, ty: &Ty) -> usize {
        self.types
            .entries
            .iter()
            .position(|entry| entry.ty == ty.physical())
            .expect("whole-program layout qualification covers every lowering type")
    }
    fn llvm(&self, ty: &Ty) -> String {
        let id = self.ty(ty);
        self.types.entries[id].llvm.clone()
    }
    fn literal(&mut self, bytes: &[u8]) -> String {
        let name = format!("k_literal_{}", self.literals);
        self.literals += 1;
        // Empty views still have a valid static address, with descriptor len 0.
        let storage = if bytes.is_empty() { &[0][..] } else { bytes };
        writeln!(
            self.globals,
            "  llvm.mlir.global private constant @{name}({}) : !llvm.array<{} x i8>",
            quoted(storage),
            storage.len()
        )
        .unwrap();
        name
    }
}

fn quoted(bytes: &[u8]) -> String {
    let mut out = String::from("\"");
    for byte in bytes {
        if (32..127).contains(byte) && !matches!(byte, b'"' | b'\\') {
            out.push(char::from(*byte));
        } else {
            write!(out, "\\{byte:02X}").unwrap();
        }
    }
    out.push('"');
    out
}

#[derive(Clone)]
enum Storage {
    Owned(Ownership),
    Borrowed,
}

// Logical ownership is independent of byte offsets: distinct zero-sized fields
// must not share a flag. Intact hook/variant/indirect owners use one leaf flag.
#[derive(Clone)]
enum Ownership {
    Trivial,
    Leaf(String),
    Fields(Vec<Ownership>),
}

impl Ownership {
    fn needs_cleanup(&self) -> bool {
        match self {
            Self::Trivial => false,
            Self::Leaf(_) => true,
            Self::Fields(fields) => fields.iter().any(Self::needs_cleanup),
        }
    }

    fn flags(&self, flags: &mut Vec<String>) {
        match self {
            Self::Leaf(flag) => flags.push(flag.clone()),
            Self::Trivial => {}
            Self::Fields(fields) => {
                for field in fields {
                    field.flags(flags);
                }
            }
        }
    }
}

#[derive(Clone)]
struct Value {
    ptr: String,
    ty: Ty,
    storage: Storage,
}

enum NativeOperand {
    Value(Value),
    Address { bits: String, ty: Ty },
}

impl Value {
    fn owned(&self) -> bool {
        matches!(self.storage, Storage::Owned(_))
    }

    fn needs_cleanup(&self) -> bool {
        match &self.storage {
            Storage::Owned(ownership) => ownership.needs_cleanup(),
            Storage::Borrowed => false,
        }
    }
}

#[derive(Clone)]
struct LoopFrame {
    id: crate::source::Span,
    header: String,
    exit: String,
    output: Option<Value>,
    regions: usize,
}

struct Emitter<'m, 'p> {
    module: &'m mut Module<'p>,
    locals: Vec<Value>,
    result: Ty,
    context: String,
    entry: String,
    code: String,
    next: usize,
    regions: crate::ir::cleanup::Regions<Value>,
    loops: Vec<LoopFrame>,
    frozen_bytes: Vec<(String, (String, String))>,
    pipe_inputs: std::collections::BTreeMap<crate::source::Span, NativeOperand>,
    span: Option<crate::source::Span>,
}

impl<'m, 'p> Emitter<'m, 'p> {
    fn new(module: &'m mut Module<'p>, result: Ty) -> Self {
        Self {
            module,
            locals: vec![],
            result,
            context: "%ctx".into(),
            entry: String::from(
                "    %one = arith.constant 1 : i64\n    %false = arith.constant false\n    %true = arith.constant true\n",
            ),
            code: String::new(),
            next: 0,
            regions: crate::ir::cleanup::Regions::default(),
            loops: vec![],
            frozen_bytes: vec![],
            pipe_inputs: Default::default(),
            span: None,
        }
    }
    fn source(module: &'m mut Module<'p>, id: usize, function: &Instance) -> String {
        let signature = &function.signature;
        let result = signature.result.clone();
        let params = signature.params.clone();
        module.program.functions[function.declaration]
            .loans
            .check_roots(function.locals.len(), module.program, function.declaration);
        let mut this = Self::new(module, result.clone());
        let mut header = format!("  llvm.func internal @k_fn_{id}(%ctx: {PTR}");
        let mut param = 0;
        for local in &function.locals {
            if local.parameter {
                let parameter = &params[param];
                let ty = &parameter.ty;
                assert_eq!(local.mutable, parameter.mutable);
                let llvm = this.module.llvm(ty);
                write!(header, ", %arg{param}: {llvm}").unwrap();
                let slot = this.slot(ty, false);
                writeln!(
                    this.entry,
                    "    llvm.store %arg{param}, {} : {llvm}, {PTR}",
                    slot.ptr
                )
                .unwrap();
                this.initialized(&slot, true);
                if slot.needs_cleanup() {
                    this.regions.register_parameter(slot.clone());
                }
                if !local.mutable && *ty == Ty::Bytes {
                    // Immutable parameter bindings cannot mutate their buffer. Snapshot
                    // while initialized; a later ownership transfer forbids any
                    // further reads through this local. Unrelated runtime calls
                    // cannot invalidate that checked immutability.
                    let descriptor = this.descriptor(&slot);
                    this.frozen_bytes.push((slot.ptr.clone(), descriptor));
                }
                this.locals.push(slot);
                param += 1;
            } else {
                let slot = this.slot(&local.ty, false);
                this.locals.push(slot);
            }
        }
        assert_eq!(param, params.len());
        if this.module.program.inhabited(&result) {
            let llvm = this.module.llvm(&result);
            writeln!(header, ") -> {llvm} {{").unwrap();
        } else {
            writeln!(header, ") {{").unwrap();
        }
        if let Some(value) = this.block(&function.body) {
            this.return_value(&value);
        }
        format!("{header}{}{}  }}\n", this.entry, this.code)
    }
    fn fresh(&mut self) -> String {
        let id = self.next;
        self.next += 1;
        format!("%v{id}")
    }
    fn label(&mut self) -> String {
        let id = self.next;
        self.next += 1;
        format!("b{id}")
    }
    fn line(&mut self, text: impl AsRef<str>) {
        writeln!(self.code, "    {}", text.as_ref()).unwrap();
    }
    fn mark(&mut self, label: &str) {
        writeln!(self.code, "  ^{label}:").unwrap();
    }
    fn br(&mut self, label: &str) {
        self.line(format!("cf.br ^{label}"));
    }
    fn cond(&mut self, value: &str, yes: &str, no: &str) {
        self.line(format!("cf.cond_br {value}, ^{yes}, ^{no}"));
    }
    fn op(&mut self, operation: impl AsRef<str>) -> String {
        let value = self.fresh();
        self.line(format!("{value} = {}", operation.as_ref()));
        value
    }
    fn constant(&mut self, value: i64) -> String {
        self.op(format!("arith.constant {value} : i64"))
    }
    fn cmp(&mut self, predicate: &str, left: &str, right: &str) -> String {
        self.op(format!("arith.cmpi {predicate}, {left}, {right} : i64"))
    }
    fn call(
        &mut self,
        name: &str,
        args: &[(String, String)],
        result: Option<&str>,
    ) -> Option<String> {
        self.call_target(&format!("@{name}"), args, result)
    }
    fn call_target(
        &mut self,
        target: &str,
        args: &[(String, String)],
        result: Option<&str>,
    ) -> Option<String> {
        let values = args
            .iter()
            .map(|(value, _)| value.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let types = args
            .iter()
            .map(|(_, ty)| ty.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let callee_type = if target.starts_with('%') {
            "!llvm.ptr, "
        } else {
            ""
        };
        let text = format!(
            "llvm.call {target}({values}) : {callee_type}({types}) -> {}",
            result.unwrap_or("()")
        );
        if result.is_some() {
            Some(self.op(text))
        } else {
            self.line(text);
            None
        }
    }
    fn rt(&mut self, name: &str, args: &[(&str, &str)], result: Option<&str>) -> Option<String> {
        self.call(
            name,
            &args
                .iter()
                .map(|(v, t)| (v.to_string(), t.to_string()))
                .collect::<Vec<_>>(),
            result,
        )
    }
    fn offset(&mut self, ptr: &str, bytes: u64) -> String {
        let offset = self.constant(i64::try_from(bytes).expect("hosted addressable layout"));
        self.op(format!(
            "llvm.getelementptr {ptr}[{offset}] : ({PTR}, i64) -> {PTR}, i8"
        ))
    }
    fn load_raw(&mut self, ptr: &str, llvm: &str) -> String {
        self.op(format!("llvm.load {ptr} : {PTR} -> {llvm}"))
    }
    fn store_raw(&mut self, ptr: &str, value: &str, llvm: &str) {
        self.line(format!("llvm.store {value}, {ptr} : {llvm}, {PTR}"));
    }
    fn load(&mut self, value: &Value) -> String {
        let llvm = self.module.llvm(&value.ty);
        self.load_raw(&value.ptr, &llvm)
    }
    fn alloca(&mut self, llvm: &str, align: u64) -> String {
        let ptr = self.fresh();
        writeln!(
            self.entry,
            "    {ptr} = llvm.alloca %one x {llvm} {{alignment = {align} : i64}} : (i64) -> {PTR}"
        )
        .unwrap();
        ptr
    }
    fn slot(&mut self, ty: &Ty, temporary: bool) -> Value {
        let llvm = self.module.llvm(ty);
        let id = self.module.ty(ty);
        let align = self.module.types.entries[id].align;
        let ptr = self.alloca(&llvm, align);
        let ownership = self.ownership(ty);
        let value = Value {
            ptr,
            ty: ty.clone(),
            storage: Storage::Owned(ownership),
        };
        if temporary && value.needs_cleanup() {
            self.regions.register(value.clone());
        }
        value
    }
    fn ownership(&mut self, ty: &Ty) -> Ownership {
        if !self.module.program.needs_drop(ty) {
            return Ownership::Trivial;
        }
        if self.module.program.product_len(ty).is_some()
            && self.module.program.destructor(ty).is_none()
        {
            let crate::ir::cleanup::Contents::Fields(fields) =
                self.module.program.destruction(ty).contents
            else {
                unreachable!("record fields")
            };
            return Ownership::Fields(fields.iter().map(|ty| self.ownership(ty)).collect());
        }
        let flag = self.alloca("i1", 1);
        writeln!(self.entry, "    llvm.store %false, {flag} : i1, {PTR}").unwrap();
        Ownership::Leaf(flag)
    }

    fn initialized(&mut self, value: &Value, yes: bool) {
        if let Storage::Owned(ownership) = &value.storage {
            let mut flags = vec![];
            ownership.flags(&mut flags);
            for flag in flags {
                self.store_raw(&flag, if yes { "%true" } else { "%false" }, "i1");
            }
        }
    }
    fn materialize(&mut self, ty: &Ty, ssa: &str) -> Value {
        let value = self.slot(ty, true);
        let llvm = self.module.llvm(ty);
        self.store_raw(&value.ptr, ssa, &llvm);
        self.initialized(&value, true);
        value
    }
    fn unit(&mut self) -> Value {
        let llvm = self.module.llvm(&Ty::Unit);
        let zero = self.op(format!("llvm.mlir.zero : {llvm}"));
        self.materialize(&Ty::Unit, &zero)
    }
    fn copy_value(&mut self, source: &Value) -> Value {
        let loaded = self.load(source);
        self.materialize(&source.ty, &loaded)
    }
    fn transfer(&mut self, target: &Value, source: &Value) {
        assert!(
            source.owned(),
            "transfer requires independently owned storage"
        );
        assert_eq!(
            target.ty.physical(),
            source.ty.physical(),
            "checked transfer type"
        );
        let loaded = self.load(source);
        let llvm = self.module.llvm(&source.ty);
        self.store_raw(&target.ptr, &loaded, &llvm);
        self.initialized(source, false);
        self.initialized(target, true);
    }
    fn drop_value(&mut self, value: &Value) {
        if let Storage::Owned(Ownership::Fields(fields)) = &value.storage {
            for (field, ownership) in fields.iter().enumerate() {
                if ownership.needs_cleanup() {
                    let child = self.field(value, field);
                    self.drop_value(&child);
                }
            }
        } else if let Storage::Owned(Ownership::Leaf(flag)) = &value.storage {
            let initialized = self.load_raw(flag, "i1");
            let drop = self.label();
            let done = self.label();
            self.cond(&initialized, &drop, &done);
            self.mark(&drop);
            let id = self.module.ty(&value.ty);
            let context = self.context.clone();
            self.rt(
                &format!("k_drop_{id}"),
                &[(&context, PTR), (&value.ptr, PTR)],
                None,
            );
            self.initialized(value, false);
            self.br(&done);
            self.mark(&done);
        }
    }
    fn push_region(&mut self) {
        self.regions.push();
    }
    fn pop_region(&mut self, continuing: bool) {
        let values = self.regions.pop();
        if continuing {
            for value in values.iter().rev() {
                self.drop_value(value);
            }
        }
    }
    fn cleanup(&mut self) {
        self.cleanup_from(0);
    }
    fn cleanup_from(&mut self, boundary: usize) {
        let values = self
            .regions
            .reverse_from(boundary)
            .cloned()
            .collect::<Vec<_>>();
        for value in &values {
            self.drop_value(value);
        }
    }
    fn return_value(&mut self, value: &Value) {
        assert!(value.owned(), "return requires an acquired value");
        assert_eq!(value.ty.physical(), self.result.physical());
        let result = self.load(value);
        self.initialized(value, false);
        self.cleanup();
        let llvm = self.module.llvm(&value.ty);
        self.line(format!("llvm.return {result} : {llvm}"));
    }
    fn location(&mut self) -> (String, String) {
        let span = self.span.expect("source operation or checked hosted entry");
        let (global, len) = if let Some(location) = self.module.locations.get(&span) {
            location.clone()
        } else {
            let label = crate::source::location(self.module.sources, span);
            let location = (self.module.literal(label.as_bytes()), label.len());
            self.module.locations.insert(span, location.clone());
            location
        };
        let address = self.op(format!("llvm.mlir.addressof @{global} : {PTR}"));
        let length = self.constant(len as i64);
        (address, length)
    }
    fn trap(&mut self, code: i64) {
        let code = self.constant(code);
        let (data, length) = self.location();
        self.rt(
            "k_rt_trap",
            &[(&code, "i64"), (&data, PTR), (&length, "i64")],
            None,
        );
        self.line("llvm.unreachable");
    }
    fn trap_if(&mut self, condition: &str, code: i64) {
        let trap = self.label();
        let done = self.label();
        self.cond(condition, &trap, &done);
        self.mark(&trap);
        self.trap(code);
        self.mark(&done);
    }
    fn field(&mut self, value: &Value, field: usize) -> Value {
        let ty = self.module.program.field_type(&value.ty, field);
        let layout = self.module.ty(&value.ty);
        let offset = if matches!(&value.ty, Ty::Array(..)) {
            self.module.types.entries[self.module.ty(&ty)].size * field as u64
        } else {
            self.module.types.entries[layout].offsets[field]
        };
        Value {
            ptr: self.offset(&value.ptr, offset),
            ty,
            storage: match &value.storage {
                Storage::Owned(Ownership::Fields(fields)) => Storage::Owned(fields[field].clone()),
                Storage::Owned(Ownership::Trivial) => Storage::Owned(Ownership::Trivial),
                // A hook-bearing owner stays intact; its field addresses are
                // borrowed for copies and initialized replacement only.
                _ => Storage::Borrowed,
            },
        }
    }
    fn pattern_projection(
        &mut self,
        value: &Value,
        projection: &[crate::ir::PatternProjection],
    ) -> Value {
        let mut address = value.clone();
        for step in projection {
            address = match step {
                crate::ir::PatternProjection::Field(field) => self.field(&address, *field),
                crate::ir::PatternProjection::Variant(tag) => {
                    let ty = self
                        .module
                        .program
                        .payload_type(&address.ty, *tag)
                        .expect("checked payload projection");
                    self.payload(&address, &ty)
                }
                crate::ir::PatternProjection::Deref => {
                    let Ty::Reference { referent, .. } = &address.ty else {
                        unreachable!("checked pattern dereference")
                    };
                    Value {
                        ptr: if address.ty.is_slice_reference() {
                            address.ptr.clone()
                        } else {
                            self.load(&address)
                        },
                        ty: *referent.clone(),
                        storage: Storage::Borrowed,
                    }
                }
            };
        }
        address
    }

    fn branch_match(
        &mut self,
        test: MatchTest,
        ty: &Ty,
        value: Option<&str>,
        selected: &str,
        next: &str,
    ) {
        match test {
            MatchTest::Variant(tag) => {
                let number = self.constant(tag.number() as i64);
                let test = self.cmp("eq", value.expect("constructor tag"), &number);
                self.cond(&test, selected, next);
            }
            MatchTest::Bool(value_test) => {
                let value = value.expect("bool match value");
                if value_test {
                    self.cond(value, selected, next);
                } else {
                    self.cond(value, next, selected);
                }
            }
            MatchTest::Integer { low, high } => {
                let Ty::Integer(kind) = *ty else {
                    unreachable!("checked integer match")
                };
                let value = value.expect("integer match value");
                let lower = self.integer_constant(kind, low);
                let condition = if low == high {
                    self.integer_cmp(kind, "eq", value, &lower)
                } else {
                    let upper = self.integer_constant(kind, high);
                    let ge = self.integer_cmp(
                        kind,
                        if kind.signed() { "sge" } else { "uge" },
                        value,
                        &lower,
                    );
                    let le = self.integer_cmp(
                        kind,
                        if kind.signed() { "sle" } else { "ule" },
                        value,
                        &upper,
                    );
                    self.op(format!("arith.andi {ge}, {le} : i1"))
                };
                self.cond(&condition, selected, next);
            }
            MatchTest::Record | MatchTest::Catchall => self.br(selected),
        }
    }

    fn install_pattern(&mut self, value: &Value, bindings: &[crate::ir::PatternBinding]) {
        for binding in bindings {
            let address = self.pattern_projection(value, &binding.projection);
            let destination = self.locals[binding.local].clone();
            let loaded = if binding.passing.borrowed() {
                address.ptr
            } else {
                self.load(&address)
            };
            let llvm = self.module.llvm(&destination.ty);
            self.store_raw(&destination.ptr, &loaded, &llvm);
            self.initialized(&destination, true);
        }
    }
    fn discard_pattern(&mut self, bindings: &[crate::ir::PatternBinding]) {
        for binding in crate::ir::PatternBinding::discarded(bindings) {
            let local = self.locals[binding.local].clone();
            self.drop_value(&local);
            self.initialized(&local, false);
        }
    }
    fn payload(&mut self, value: &Value, ty: &Ty) -> Value {
        Value {
            ptr: self.offset(&value.ptr, 8),
            ty: ty.clone(),
            storage: Storage::Borrowed,
        }
    }
    fn consume_payload(&mut self, parent: &Value, ty: &Ty) -> Value {
        assert!(
            parent.owned(),
            "variant consumption requires an acquired value"
        );
        let address = self.payload(parent, ty);
        let loaded = self.load(&address);
        let output = self.materialize(ty, &loaded);
        self.initialized(parent, false);
        output
    }
    fn construct(&mut self, ty: &Ty, tag: Tag, payload: Option<&Value>) -> Value {
        if matches!(ty, Ty::BuiltinEnum(kind) if kind.variants().iter().all(|variant| variant.payload().is_none()))
        {
            let tag = self.constant(tag.number() as i64);
            return self.materialize(ty, &tag);
        }
        let value = self.slot(ty, true);
        self.write_variant_header(&value, tag);
        if let Some(payload) = payload {
            let destination = self.payload(&value, &payload.ty);
            self.transfer(&destination, payload);
        }
        self.initialized(&value, true);
        value
    }
    fn write_variant_header(&mut self, value: &Value, tag: Tag) {
        let llvm = self.module.llvm(&value.ty);
        let zero = self.op(format!("llvm.mlir.zero : {llvm}"));
        self.store_raw(&value.ptr, &zero, &llvm);
        let number = self.constant(tag.number() as i64);
        self.store_raw(&value.ptr, &number, "i64");
    }
    fn block(&mut self, block: &Block) -> Option<Value> {
        let output = if block.ty != Ty::Never {
            Some(self.slot(&block.ty, true))
        } else {
            None
        };
        self.push_region();
        let mut continuing = true;
        for statement in &block.statements {
            if !continuing {
                break;
            }
            continuing = self.statement(statement);
        }
        if continuing {
            self.push_region();
            let tail = match &block.tail {
                Some(tail) => self.expr(tail),
                None => Some(self.unit()),
            };
            continuing = tail.is_some();
            if let Some(tail) = tail {
                self.transfer(output.as_ref().expect("continuing block type"), &tail);
            }
            self.pop_region(continuing);
        }
        self.pop_region(continuing);
        if continuing { output } else { None }
    }
    fn statement(&mut self, statement: &Stmt) -> bool {
        // Lexical bindings belong below, not inside, their initializer region.
        match statement {
            Stmt::Let { local, .. } => self.regions.register(self.locals[*local].clone()),
            Stmt::Destructure { bindings, .. } => {
                for binding in bindings.iter().filter(|binding| !binding.discard) {
                    self.regions.register(self.locals[binding.local].clone());
                }
            }
            _ => {}
        }
        self.push_region();
        let continuing = match statement {
            Stmt::Let { local, value } => {
                if let Some(value) = self.expr(value) {
                    let local = self.locals[*local].clone();
                    self.transfer(&local, &value);
                    true
                } else {
                    false
                }
            }
            Stmt::Discard { local, value } => {
                if let Some(value) = self.expr(value) {
                    let local = self.locals[*local].clone();
                    self.transfer(&local, &value);
                    self.regions.register(local);
                    true
                } else {
                    false
                }
            }
            Stmt::Destructure { bindings, value } => {
                if let Some(value) = self.expr(value) {
                    assert!(
                        value.owned(),
                        "whole-record destructuring requires an acquired owner"
                    );
                    // All fields relocate before disabling the aggregate's cleanup;
                    // no user operation or failure occurs within this transfer.
                    self.install_pattern(&value, bindings);
                    self.initialized(&value, false);
                    self.discard_pattern(bindings);
                    true
                } else {
                    false
                }
            }
            Stmt::Assign { target, value } => {
                if let Some(value) = self.expr(value) {
                    let target_value = self
                        .expr(target)
                        .expect("checked assignment place continues");
                    if target_value.owned() {
                        self.drop_value(&target_value);
                    } else if self.module.program.needs_drop(&target_value.ty) {
                        let id = self.module.ty(&target_value.ty);
                        let context = self.context.clone();
                        self.rt(
                            &format!("k_drop_{id}"),
                            &[(&context, PTR), (&target_value.ptr, PTR)],
                            None,
                        );
                    }
                    self.transfer(&target_value, &value);
                    true
                } else {
                    false
                }
            }
            Stmt::Return(value) => {
                if let Some(value) = self.expr(value) {
                    self.return_value(&value);
                }
                false
            }
            Stmt::Expr(value) => self.expr(value).is_some(),
            Stmt::Break { target, value } => {
                let frame = self
                    .loops
                    .iter()
                    .rev()
                    .find(|frame| frame.id == *target)
                    .expect("checked jump target")
                    .clone();
                let value = match value {
                    Some(value) => Some(self.expr(value).expect("checked break payload continues")),
                    None if frame.output.is_some() => Some(self.unit()),
                    None => None,
                };
                if let Some(value) = value {
                    self.transfer(frame.output.as_ref().expect("valued loop"), &value);
                }
                self.cleanup_from(frame.regions);
                self.br(&frame.exit);
                false
            }
            Stmt::Continue { target } => {
                let frame = self
                    .loops
                    .iter()
                    .rev()
                    .find(|frame| frame.id == *target)
                    .expect("checked jump target")
                    .clone();
                self.cleanup_from(frame.regions);
                self.br(&frame.header);
                false
            }
            Stmt::While {
                target,
                condition,
                body,
                continuing,
            } => {
                self.loop_body(*target, Some(condition), body, None, *continuing);
                *continuing
            }
        };
        self.pop_region(continuing);
        continuing
    }
    fn loop_body(
        &mut self,
        id: crate::source::Span,
        condition: Option<&Expr>,
        body: &Block,
        output: Option<Value>,
        continuing: bool,
    ) {
        let frame = LoopFrame {
            id,
            header: self.label(),
            exit: self.label(),
            output,
            regions: self.regions.len(),
        };
        self.loops.push(frame.clone());
        self.br(&frame.header);
        self.mark(&frame.header);
        let enter_body = if let Some(condition) = condition {
            let loop_body = self.label();
            if let Some(ssa) = self.bool_region(condition) {
                self.cond(&ssa, &loop_body, &frame.exit);
                self.mark(&loop_body);
                true
            } else {
                false
            }
        } else {
            true
        };
        if enter_body {
            self.push_region();
            let backedge = self.block(body).is_some();
            self.pop_region(backedge);
            if backedge {
                self.br(&frame.header);
            }
        }
        self.loops.pop();
        if continuing {
            self.mark(&frame.exit);
        }
    }
    fn expr(&mut self, expr: &Expr) -> Option<Value> {
        // Scope the emitter's diagnostic site, not runtime ambient state.
        // Operand/callee traps use their own checked spans; an enclosing
        // operation resumes its span after all operands have completed.
        let previous = self.span.replace(expr.span);
        let value = self.expression(expr);
        self.span = previous;
        value
    }
    fn expression(&mut self, expr: &Expr) -> Option<Value> {
        let value = match &expr.kind {
            ExprKind::Pipe { input, slot, stage } => {
                let value = self.prepare(input)?;
                assert!(self.pipe_inputs.insert(*slot, value).is_none());
                let result = self.expr(stage);
                self.pipe_inputs.remove(slot);
                return result;
            }
            ExprKind::PipeInput { slot, .. } => {
                let NativeOperand::Value(value) = self.take_pipe_input(*slot, &expr.ty) else {
                    unreachable!("pipe value read outside activation")
                };
                return Some(value);
            }
            ExprKind::Sequence { prefix, terminal } => {
                for operand in prefix {
                    self.prepare(operand)?;
                }
                return self.expr(terminal);
            }
            ExprKind::NumericLiteral => unreachable!("unselected literal in checked program"),
            ExprKind::Float(bits) => {
                let llvm = self.module.llvm(&expr.ty);
                let value = self.op(format!("arith.constant 0x{bits:X} : {llvm}"));
                self.materialize(&expr.ty, &value)
            }
            ExprKind::Int(value) => {
                let value = self.integer_constant(
                    expr.ty.integer().expect("integer literal"),
                    i128::from(*value),
                );
                self.materialize(&expr.ty, &value)
            }
            ExprKind::Bool(value) => {
                self.materialize(&Ty::Bool, if *value { "%true" } else { "%false" })
            }
            ExprKind::Bytes(bytes) => {
                let name = self.module.literal(bytes);
                let data = self.op(format!("llvm.mlir.addressof @{name} : {PTR}"));
                let length = self.constant(bytes.len() as i64);
                self.view(&data, &length, &expr.ty)
            }
            ExprKind::Unit => self.unit(),
            ExprKind::Local(id) => self.locals[*id].clone(),
            ExprKind::Function { function, .. } => {
                self.module.pointer_entries.insert(*function);
                let address = self.op(format!("llvm.mlir.addressof @k_fp_{function} : {PTR}"));
                self.materialize(&expr.ty, &address)
            }
            ExprKind::VariantFunction(tag) => {
                let next = self.module.variant_entries.len();
                let id = *self
                    .module
                    .variant_entries
                    .entry((*tag, expr.ty.clone()))
                    .or_insert(next);
                let address = self.op(format!("llvm.mlir.addressof @k_variant_{id} : {PTR}"));
                self.materialize(&expr.ty, &address)
            }
            ExprKind::Copy(inner) => {
                let source = self.expr(inner)?;
                self.copy_value(&source)
            }
            ExprKind::Move(inner) => {
                let value = self.expr(inner)?;
                let output = self.slot(&expr.ty, true);
                self.transfer(&output, &value);
                output
            }
            ExprKind::Coerce(inner) => {
                let mut value = self.expr(inner)?;
                assert!(
                    layout::coercion_preserves_storage(&value.ty, &expr.ty),
                    "checked representation-preserving coercion"
                );
                value.ty = expr.ty.clone();
                value
            }
            ExprKind::Borrow(inner) => {
                if let ExprKind::PipeInput { slot, .. } = inner.kind {
                    let NativeOperand::Address { bits, .. } = self.take_pipe_input(slot, &expr.ty)
                    else {
                        unreachable!("pipe borrow activates a prepared address");
                    };
                    return Some(self.materialize(&expr.ty, &bits));
                }
                let place = self.expr(inner)?;
                let bits = self.reference_bits(&place, &expr.ty);
                self.materialize(&expr.ty, &bits)
            }
            ExprKind::Deref(inner) => {
                let reference = self.expr(inner)?;
                // An unsized place carries the existing descriptor address as a
                // lowering recipe, not a stored Slice value or its element address.
                let ptr = if reference.ty.is_slice_reference() {
                    reference.ptr
                } else {
                    self.load(&reference)
                };
                Value {
                    ty: expr.ty.clone(),
                    ptr,
                    storage: Storage::Borrowed,
                }
            }
            ExprKind::Field(inner, field) => {
                let inner = self.expr(inner)?;
                self.field(&inner, *field)
            }
            ExprKind::Index { base, index } => {
                // Preserve the base address before effects; load mutable sequence
                // metadata only after the index completes.
                let base = self.expr(base)?;
                let index = self.expr(index)?;
                let index = self.load(&index);
                let ptr = if matches!(base.ty, Ty::List(_)) {
                    let handle = self.load(&base);
                    let (site, length) = self.location();
                    self.rt(
                        "k_rt_list_at",
                        &[
                            (&handle, PTR),
                            (&index, "i64"),
                            (&site, PTR),
                            (&length, "i64"),
                        ],
                        Some(PTR),
                    )
                    .unwrap()
                } else {
                    let (data, length) = self.descriptor(&base);
                    let invalid = self.cmp("uge", &index, &length);
                    self.trap_if(&invalid, 2);
                    let llvm = self.module.llvm(&expr.ty);
                    self.op(format!("llvm.getelementptr inbounds {data}[{index}] : ({PTR}, i64) -> {PTR}, {llvm}"))
                };
                Value {
                    ptr,
                    ty: expr.ty.clone(),
                    storage: Storage::Borrowed,
                }
            }
            ExprKind::Unary(op, inner) => {
                let value = self.expr(inner)?;
                let value = self.load(&value);
                let result = match op {
                    Unary::Neg if matches!(expr.ty, Ty::Float(_)) => {
                        let llvm = self.module.llvm(&expr.ty);
                        self.op(format!("arith.negf {value} : {llvm}"))
                    }
                    Unary::Neg => {
                        let kind = expr.ty.integer().expect("integer negation");
                        let zero = self.integer_constant(kind, 0);
                        self.numeric(kind, kind, Binary::Sub, &zero, &value)
                    }
                    Unary::Not => self.op(format!("arith.xori {value}, %true : i1")),
                    Unary::BitNot => {
                        let kind = expr.ty.integer().expect("integer complement");
                        let ones = self.integer_constant(kind, -1);
                        self.op(format!("arith.xori {value}, {ones} : i{}", kind.width()))
                    }
                };
                self.materialize(&expr.ty, &result)
            }
            ExprKind::Binary(op, left, right) => return self.binary(*op, left, right, &expr.ty),
            ExprKind::Call {
                target,
                args,
                origins: _,
                types: _,
                delivery,
            } => return self.invocation(target, args, delivery, &expr.ty),
            ExprKind::RepeatArray(value) => {
                // Take the value before forming the array, including the empty case.
                let value = self.expr(value)?;
                let Ty::Array(item, count) = &expr.ty else {
                    unreachable!("checked array repetition");
                };
                let layout = &self.module.types.entries[self.module.ty(item)];
                if *count == 0 || layout.size == 0 {
                    let llvm = self.module.llvm(&expr.ty);
                    let zero = self.op(format!("llvm.mlir.zero : {llvm}"));
                    self.materialize(&expr.ty, &zero)
                } else {
                    let llvm = layout.llvm.clone();
                    let bits = self.load(&value);
                    let output = self.slot(&expr.ty, true);
                    let head = self.label();
                    let fill = self.label();
                    let done = self.label();
                    let start = self.constant(0);
                    let step = self.constant(1);
                    let count = self.constant(*count as i64);
                    let index = self.fresh();
                    self.line(format!("cf.br ^{head}({start} : i64)"));
                    writeln!(self.code, "  ^{head}({index}: i64):").unwrap();
                    let more = self.cmp("ult", &index, &count);
                    self.cond(&more, &fill, &done);
                    self.mark(&fill);
                    let data = &output.ptr;
                    let address = self.op(format!("llvm.getelementptr inbounds {data}[{index}] : ({PTR}, i64) -> {PTR}, {llvm}"));
                    self.store_raw(&address, &bits, &llvm);
                    let next = self.op(format!("arith.addi {index}, {step} : i64"));
                    self.line(format!("cf.br ^{head}({next} : i64)"));
                    self.mark(&done);
                    self.initialized(&output, true);
                    output
                }
            }
            ExprKind::Record { fields } => {
                let mut prepared = Vec::new();
                // Capture addresses in written order; materialize descriptors
                // only after every initializer completes.
                for (field, operand) in fields {
                    prepared.push((*field, self.prepare(operand)?));
                }
                let output = self.slot(&expr.ty, true);
                let llvm = self.module.llvm(&output.ty);
                let zero = self.op(format!("llvm.mlir.zero : {llvm}"));
                self.store_raw(&output.ptr, &zero, &llvm);
                for (field, value) in prepared {
                    let destination = self.field(&output, field);
                    match value {
                        NativeOperand::Value(value) => self.transfer(&destination, &value),
                        NativeOperand::Address { bits, ty } => {
                            let llvm = self.module.llvm(&ty);
                            self.store_raw(&destination.ptr, &bits, &llvm);
                        }
                    }
                }
                self.initialized(&output, true);
                output
            }
            ExprKind::Construct { tag, payload } => {
                let payload = match payload {
                    Some(payload) => Some(self.expr(payload)?),
                    None => None,
                };
                self.construct(&expr.ty, *tag, payload.as_ref())
            }
            ExprKind::Try { operand, plan } => return self.try_expr(operand, *plan, &expr.ty),
            ExprKind::If {
                condition,
                then_block,
                else_block,
            } => {
                let condition = self.bool_region(condition)?;
                let output = if expr.ty != Ty::Never {
                    Some(self.slot(&expr.ty, true))
                } else {
                    None
                };
                let yes = self.label();
                let no = self.label();
                let join = self.label();
                self.cond(&condition, &yes, &no);
                self.mark(&yes);
                let then_value = self.block(then_block);
                let then_continues = then_value.is_some();
                if let Some(value) = then_value {
                    self.transfer(output.as_ref().unwrap(), &value);
                    self.br(&join);
                }
                self.mark(&no);
                let else_value = match else_block {
                    Some(block) => self.block(block),
                    None => Some(self.unit()),
                };
                let else_continues = else_value.is_some();
                if let Some(value) = else_value {
                    self.transfer(output.as_ref().unwrap(), &value);
                    self.br(&join);
                }
                if !then_continues && !else_continues {
                    return None;
                }
                self.mark(&join);
                output.unwrap()
            }
            ExprKind::Match {
                value,
                dereferences,
                consuming,
                retain_support,
                arms,
            } => {
                return self.matching(
                    value,
                    *dereferences,
                    *consuming,
                    *retain_support,
                    arms,
                    &expr.ty,
                );
            }
            ExprKind::Declaration {
                value,
                candidates,
                failure,
            } => {
                return self.declaration(value, candidates, failure.as_ref(), &expr.ty);
            }
            ExprKind::Loop { target, body } => {
                let continuing = self.module.program.inhabited(&expr.ty);
                let output = continuing.then(|| self.slot(&expr.ty, true));
                self.loop_body(*target, None, body, output.clone(), continuing);
                return output;
            }
            ExprKind::Block(block) => return self.block(block),
        };
        if !self.module.program.inhabited(&expr.ty) {
            // A Never local is uninhabited: no enclosing operation can run.
            self.line("llvm.unreachable");
            None
        } else {
            Some(value)
        }
    }
    fn bool_region(&mut self, expression: &Expr) -> Option<String> {
        self.push_region();
        let value = self.expr(expression);
        // Freeze the bits before Drop can mutate their source. A crossed exit
        // already emitted cleanup; still retire its region bookkeeping.
        let bits = value.as_ref().map(|value| self.load(value));
        self.pop_region(bits.is_some());
        bits
    }

    fn binary(&mut self, op: Binary, left: &Expr, right: &Expr, ty: &Ty) -> Option<Value> {
        if matches!(op, Binary::And | Binary::Or) {
            let left = self.bool_region(left)?;
            let output = self.slot(&Ty::Bool, true);
            self.store_raw(&output.ptr, &left, "i1");
            let rhs = self.label();
            let join = self.label();
            if op == Binary::And {
                self.cond(&left, &rhs, &join);
            } else {
                self.cond(&left, &join, &rhs);
            }
            self.mark(&rhs);
            if let Some(right) = self.bool_region(right) {
                self.store_raw(&output.ptr, &right, "i1");
                self.br(&join);
            }
            self.mark(&join);
            return Some(output);
        }
        let left = self.expr(left)?;
        let left_bits = self.load(&left);
        let right = self.expr(right)?;
        let right_bits = self.load(&right);
        let value = self.eager_binary(op, (&left.ty, &right.ty), &left_bits, &right_bits);
        Some(self.materialize(ty, &value))
    }

    fn eager_binary(&mut self, op: Binary, types: (&Ty, &Ty), left: &str, right: &str) -> String {
        let operand_type = self.module.llvm(types.0);
        let kind = types.0.integer();
        if matches!(types.0, Ty::Float(_)) {
            let operation = match op {
                Binary::Add => "addf",
                Binary::Sub => "subf",
                Binary::Mul => "mulf",
                Binary::Div => "divf",
                _ => "cmpf",
            };
            let operands = if operation == "cmpf" {
                let predicate = match op {
                    Binary::Eq => "oeq",
                    Binary::Ne => "une",
                    Binary::Lt => "olt",
                    Binary::Le => "ole",
                    Binary::Gt => "ogt",
                    Binary::Ge => "oge",
                    _ => unreachable!("checked float operator"),
                };
                format!("{predicate}, {left}, {right}")
            } else {
                format!("{left}, {right}")
            };
            return self.op(format!("arith.{operation} {operands} : {operand_type}"));
        }
        match op {
            Binary::Add
            | Binary::Sub
            | Binary::Mul
            | Binary::Div
            | Binary::Rem
            | Binary::BitAnd
            | Binary::BitXor
            | Binary::BitOr
            | Binary::Shl
            | Binary::Shr => self.numeric(
                kind.expect("integer operator"),
                types.1.integer().expect("integer operand"),
                op,
                left,
                right,
            ),
            Binary::Eq | Binary::Ne | Binary::Lt | Binary::Le | Binary::Gt | Binary::Ge => {
                let signed = kind.is_none_or(|kind| kind.signed());
                let predicate = match op {
                    Binary::Eq => "eq",
                    Binary::Ne => "ne",
                    Binary::Lt => {
                        if signed {
                            "slt"
                        } else {
                            "ult"
                        }
                    }
                    Binary::Le => {
                        if signed {
                            "sle"
                        } else {
                            "ule"
                        }
                    }
                    Binary::Gt => {
                        if signed {
                            "sgt"
                        } else {
                            "ugt"
                        }
                    }
                    _ => {
                        if signed {
                            "sge"
                        } else {
                            "uge"
                        }
                    }
                };
                self.op(format!(
                    "arith.cmpi {predicate}, {left}, {right} : {operand_type}"
                ))
            }
            _ => unreachable!("short-circuit handled separately"),
        }
    }
    fn try_expr(&mut self, operand: &Expr, plan: crate::ir::Propagation, ty: &Ty) -> Option<Value> {
        let value = self.expr(operand)?;
        let residual_ty = self.module.program.payload_type(&value.ty, plan.residual);
        let tag = self.load_raw(&value.ptr, "i64");
        let success_tag = self.constant(plan.success.number() as i64);
        let residual_tag = self.constant(plan.residual.number() as i64);
        let success = self.label();
        let check_residual = self.label();
        let residual = self.label();
        let invalid = self.label();
        let test = self.cmp("eq", &tag, &success_tag);
        self.cond(&test, &success, &check_residual);
        self.mark(&check_residual);
        let test = self.cmp("eq", &tag, &residual_tag);
        self.cond(&test, &residual, &invalid);
        self.mark(&invalid);
        self.line("llvm.unreachable");
        self.mark(&residual);
        match residual_ty {
            Some(ty) if !self.module.program.inhabited(&ty) => self.line("llvm.unreachable"),
            ty => {
                let payload = ty.as_ref().map(|ty| self.consume_payload(&value, ty));
                if payload.is_none() {
                    self.initialized(&value, false);
                }
                let result_ty = self.result.clone();
                let result = self.construct(&result_ty, plan.residual, payload.as_ref());
                self.return_value(&result);
            }
        }
        self.mark(&success);
        if self.module.program.inhabited(ty) {
            Some(self.consume_payload(&value, ty))
        } else {
            self.line("llvm.unreachable");
            None
        }
    }
    fn prepare_owned(&mut self, value: &Expr) -> Option<Value> {
        let acquired = self.expr(value)?;
        assert!(
            value.is_value(),
            "owned operands must be acquired during checking"
        );
        let prepared = self.slot(&value.ty, true);
        self.transfer(&prepared, &acquired);
        Some(prepared)
    }
    fn take_pipe_input(&mut self, slot: crate::source::Span, target: &Ty) -> NativeOperand {
        // Moving the lowering recipe into this call does not transfer the
        // runtime owner. Only activation may disarm its preparation slot.
        let mut operand = self.pipe_inputs.remove(&slot).expect("prepared pipe input");
        let ty = match &mut operand {
            NativeOperand::Value(value) => &mut value.ty,
            NativeOperand::Address { ty, .. } => ty,
        };
        assert!(layout::coercion_preserves_storage(ty, target));
        ty.clone_from(target);
        operand
    }

    fn prepare(&mut self, operand: &PreparedOperand) -> Option<NativeOperand> {
        let mut recipe = &operand.value;
        while let ExprKind::Coerce(inner) = &recipe.kind {
            recipe = inner;
        }
        if matches!(operand.storage, OperandStorage::ReservedReference { .. })
            && let ExprKind::Borrow(address) = &recipe.kind
        {
            recipe = address;
        }
        if let ExprKind::PipeInput { slot, .. } = recipe.kind {
            return Some(self.take_pipe_input(slot, &operand.value.ty));
        }
        match operand.storage {
            OperandStorage::Owned => self.prepare_owned(&operand.value).map(NativeOperand::Value),
            OperandStorage::ReservedReference { .. } => {
                let ExprKind::Borrow(address) = &operand.value.kind else {
                    unreachable!("checked delayed borrow recipe")
                };
                assert!(matches!(
                    operand.value.ty,
                    Ty::Reference {
                        access: crate::ir::loans::Access::Exclusive,
                        ..
                    }
                ));
                let address = self.expr(address)?;
                let bits = self.reference_bits(&address, &operand.value.ty);
                Some(NativeOperand::Address {
                    bits,
                    ty: operand.value.ty.clone(),
                })
            }
        }
    }
    fn invocation(
        &mut self,
        target: &Call,
        args: &[PreparedOperand],
        delivery: &[usize],
        ty: &Ty,
    ) -> Option<Value> {
        if let Call::Function(id) = target {
            assert_eq!(
                args.len(),
                self.module.instances.functions[*id].signature.params.len()
            );
            assert!(
                args.iter().all(|operand| matches!(
                    operand.storage,
                    OperandStorage::Owned | OperandStorage::ReservedReference { .. }
                )),
                "source calls own every input"
            );
        }
        let pointer = if let Call::Pointer(callee) = target {
            let value = self.expr(callee)?;
            Some(self.load(&value))
        } else {
            None
        };
        let mut prepared = Vec::new();
        // Value arguments are fixed when evaluated, before later mutations.
        for operand in args {
            prepared.push(self.prepare(operand)?);
        }
        // Every address has completed. Only now create owned descriptor slots;
        // interrupted Sequence prefixes capture addresses without this step.
        if !delivery.is_empty() {
            let mut written = prepared.into_iter().map(Some).collect::<Vec<_>>();
            prepared = delivery
                .iter()
                .map(|&index| written[index].take().expect("checked parameter delivery"))
                .collect();
        }
        let mut prepared = prepared
            .into_iter()
            .map(|operand| match operand {
                NativeOperand::Value(value) => value,
                NativeOperand::Address { bits, ty } => self.materialize(&ty, &bits),
            })
            .collect::<Vec<_>>();
        let pointer = if matches!(target, Call::PreparedPointer) {
            let receiver = prepared.remove(0);
            assert!(matches!(&receiver.ty, Ty::Reference { referent, .. }
                if matches!(referent.as_ref(), Ty::FunctionPointer(_))));
            let address = self.load(&receiver);
            self.initialized(&receiver, false);
            Some(self.load_raw(&address, PTR))
        } else {
            pointer
        };
        match target {
            Call::Function(_) | Call::Pointer(_) | Call::PreparedPointer => {
                let indirect = pointer.is_some();
                let target = match target {
                    Call::Function(id) => format!("@k_fn_{id}"),
                    Call::Pointer(_) | Call::PreparedPointer => {
                        pointer.expect("evaluated indirect callee")
                    }
                    Call::Builtin(_) | Call::Bound(_) | Call::Callable(_) => unreachable!(),
                };
                assert!(
                    prepared.iter().all(Value::owned),
                    "activated source inputs are owned"
                );
                let mut arguments = vec![("%ctx".into(), PTR.into())];
                let output = if indirect {
                    let (output, address) = self.pointer_output(ty);
                    arguments.push((address, PTR.into()));
                    Some(output)
                } else {
                    None
                };
                for value in &prepared {
                    arguments.push((self.load(value), self.module.llvm(&value.ty)));
                }
                for value in &prepared {
                    self.initialized(value, false);
                }
                if let Some(output) = output {
                    self.pointer_call(&target, &arguments, ty, output)
                } else if self.module.program.inhabited(ty) {
                    let llvm = self.module.llvm(ty);
                    let result = self.call_target(&target, &arguments, Some(&llvm)).unwrap();
                    Some(self.materialize(ty, &result))
                } else {
                    self.call_target(&target, &arguments, None);
                    self.line("llvm.unreachable");
                    None
                }
            }
            Call::Bound(_) | Call::Callable(_) => {
                unreachable!("resolved bound method in native instance")
            }
            Call::Builtin(builtin) => {
                let value = self.builtin(*builtin, &prepared, ty)?;
                if self.module.program.inhabited(ty) {
                    Some(value)
                } else {
                    self.line("llvm.unreachable");
                    None
                }
            }
        }
    }
    fn reference_bits(&mut self, place: &Value, reference: &Ty) -> String {
        if reference.is_slice_reference() {
            let llvm = self.module.llvm(reference);
            if matches!(place.ty, Ty::List(_)) {
                let (data, len) = self.descriptor(place);
                let bits = self.op(format!("llvm.mlir.undef : {llvm}"));
                let bits = self.op(format!("llvm.insertvalue {data}, {bits}[0] : {llvm}"));
                self.op(format!("llvm.insertvalue {len}, {bits}[1] : {llvm}"))
            } else {
                assert!(matches!(place.ty, Ty::Slice(_)));
                self.load_raw(&place.ptr, &llvm)
            }
        } else {
            place.ptr.clone()
        }
    }

    fn view(&mut self, data: &str, len: &str, ty: &Ty) -> Value {
        assert!(
            matches!(ty, Ty::ByteView(_) | Ty::TextView(_)) || ty.is_slice_reference(),
            "checked view type"
        );
        let value = self.slot(ty, true);
        self.store_raw(&value.ptr, data, PTR);
        let length = self.offset(&value.ptr, 8);
        self.store_raw(&length, len, "i64");
        value
    }
    fn frozen_descriptor(&self, value: &Value) -> Option<&(String, String)> {
        self.frozen_bytes
            .iter()
            .find_map(|(slot, descriptor)| (*slot == value.ptr).then_some(descriptor))
    }
    fn descriptor(&mut self, value: &Value) -> (String, String) {
        if let Some(descriptor) = self.frozen_descriptor(value) {
            return descriptor.clone();
        }
        match value.ty {
            Ty::Array(_, count) => (value.ptr.clone(), self.constant(count as i64)),
            Ty::List(ref item) => {
                let alignment = self.module.types.entries[self.module.ty(item)].align;
                let alignment = self.constant(alignment as i64);
                let handle = self.load(value);
                let data = self
                    .rt(
                        "k_rt_list_data",
                        &[(&handle, PTR), (&alignment, "i64")],
                        Some(PTR),
                    )
                    .unwrap();
                let length = self
                    .rt("k_rt_list_len", &[(&handle, PTR)], Some("i64"))
                    .unwrap();
                (data, length)
            }
            Ty::Bytes => {
                let handle = self.load(value);
                let data = self
                    .rt("k_rt_bytes_data", &[(&handle, PTR)], Some(PTR))
                    .unwrap();
                let length = self
                    .rt("k_rt_bytes_len", &[(&handle, PTR)], Some("i64"))
                    .unwrap();
                (data, length)
            }
            Ty::ByteView(_) | Ty::TextView(_) | Ty::Slice(_) => {
                let data = self.load_raw(&value.ptr, PTR);
                let length_ptr = self.offset(&value.ptr, 8);
                let length = self.load_raw(&length_ptr, "i64");
                (data, length)
            }
            _ => unreachable!("checked bytes descriptor"),
        }
    }
    fn runtime_result(&mut self, status: &str, out: Option<(&str, &str)>, ty: &Ty) -> Value {
        let value = self.slot(ty, true);
        let llvm = self.module.llvm(ty);
        let zero_value = self.op(format!("llvm.mlir.zero : {llvm}"));
        self.store_raw(&value.ptr, &zero_value, &llvm);
        let zero = self.constant(0);
        let one = self.constant(1);
        let max_status = self.constant(crate::ir::BuiltinEnum::Io.variants().len() as i64);
        let success = self.label();
        let error_check = self.label();
        let error = self.label();
        let invalid = self.label();
        let join = self.label();
        let ok = self.cmp("eq", status, &zero);
        self.cond(&ok, &success, &error_check);
        self.mark(&success);
        if let Some((out, llvm)) = out {
            let result = self.load_raw(out, llvm);
            let payload = self.offset(&value.ptr, 8);
            self.store_raw(&payload, &result, llvm);
        }
        self.br(&join);
        self.mark(&error_check);
        let positive = self.cmp("sge", status, &one);
        let bounded = self.cmp("sle", status, &max_status);
        let valid = self.op(format!("arith.andi {positive}, {bounded} : i1"));
        self.cond(&valid, &error, &invalid);
        self.mark(&invalid);
        self.trap(6);
        self.mark(&error);
        self.store_raw(&value.ptr, &one, "i64");
        let variant = self.op(format!("arith.subi {status}, {one} : i64"));
        let payload = self.offset(&value.ptr, 8);
        self.store_raw(&payload, &variant, "i64");
        self.br(&join);
        self.mark(&join);
        self.initialized(&value, true);
        value
    }
    fn list_try_result(
        &mut self,
        status: &str,
        allocation: crate::ir::AllocationVariants,
        push_fields: Option<(usize, usize)>,
        input: &Value,
        ty: &Ty,
    ) -> Value {
        let Ty::Result(_, error_ty) = ty else {
            unreachable!("checked reservation result")
        };
        let result = self.slot(ty, true);
        let zero = self.constant(0);
        let success = self.cmp("eq", status, &zero);
        let ok = self.label();
        let err = self.label();
        let join = self.label();
        self.cond(&success, &ok, &err);
        self.mark(&ok);
        if push_fields.is_some() {
            self.initialized(input, false);
        }
        let unit = self.unit();
        let value = self.construct(ty, Tag::Ok, Some(&unit));
        self.transfer(&result, &value);
        self.br(&join);
        self.mark(&err);
        let one = self.constant(1);
        let refused = self.cmp("eq", status, &one);
        let oom = self.label();
        let overflow = self.label();
        self.cond(&refused, &oom, &overflow);
        for (label, variant) in [
            (oom, allocation.out_of_memory),
            (overflow, allocation.capacity_overflow),
        ] {
            self.mark(&label);
            let error = if let Some((item, cause)) = push_fields {
                let record = self.slot(error_ty, true);
                let llvm = self.module.llvm(error_ty);
                let zero = self.op(format!("llvm.mlir.zero : {llvm}"));
                self.store_raw(&record.ptr, &zero, &llvm);
                let destination = self.field(&record, item);
                self.transfer(&destination, input);
                let destination = self.field(&record, cause);
                let error = self.construct(&destination.ty, variant, None);
                self.transfer(&destination, &error);
                self.initialized(&record, true);
                record
            } else {
                self.construct(error_ty, variant, None)
            };
            let value = self.construct(ty, Tag::Err, Some(&error));
            self.transfer(&result, &value);
            self.br(&join);
        }
        self.mark(&join);
        result
    }
    fn list_pop(&mut self, list: &Value, ty: &Ty, some: Tag, none: Tag, front: bool) -> Value {
        let Ty::List(item) = &list.ty else {
            unreachable!("checked List.pop receiver")
        };
        let result = self.slot(ty, true);
        // Raw output is not an owner. Only success initializes it; load the
        // checked type and use normal variant construction rather than making
        // the runtime write into the enum's erased payload storage.
        let llvm = self.module.llvm(item);
        let align = self.module.types.entries[self.module.ty(item)].align;
        let out = self.alloca(&llvm, align);
        let handle = self.load(list);
        let native = if front {
            "k_rt_list_pop_front"
        } else {
            "k_rt_list_pop"
        };
        let status = self
            .rt(native, &[(&handle, PTR), (&out, PTR)], Some("i64"))
            .unwrap();
        let zero = self.constant(0);
        let present = self.cmp("eq", &status, &zero);
        let found = self.label();
        let empty = self.label();
        let join = self.label();
        self.cond(&present, &found, &empty);
        self.mark(&found);
        if self.module.program.inhabited(item) {
            self.write_variant_header(&result, some);
            let payload = self.payload(&result, item);
            let loaded = self.load_raw(&out, &llvm);
            self.store_raw(&payload.ptr, &loaded, &llvm);
            self.br(&join);
        } else {
            // An uninhabited item cannot have been inserted.
            self.line("llvm.unreachable");
        }
        self.mark(&empty);
        self.write_variant_header(&result, none);
        self.br(&join);
        self.mark(&join);
        self.initialized(&result, true);
        result
    }

    // The runtime transfers the input handle only on success. Refusal returns
    // the original input as the Err payload, not a reconstructed owner.
    fn text_owner_conversion(&mut self, name: &str, input: &Value, ty: &Ty) -> Value {
        let Ty::Result(ok_ty, _) = ty else {
            unreachable!("checked text owner conversion")
        };
        let result = self.slot(ty, true);
        let out = self.alloca(PTR, 8);
        let handle = self.load(input);
        let status = self
            .rt(name, &[(&handle, PTR), (&out, PTR)], Some("i64"))
            .unwrap();
        let zero = self.constant(0);
        let success = self.cmp("eq", &status, &zero);
        let ok = self.label();
        let err = self.label();
        let join = self.label();
        self.cond(&success, &ok, &err);
        self.mark(&ok);
        self.initialized(input, false);
        let handle = self.load_raw(&out, PTR);
        let payload = self.materialize(ok_ty, &handle);
        let value = self.construct(ty, Tag::Ok, Some(&payload));
        self.transfer(&result, &value);
        self.br(&join);
        self.mark(&err);
        let value = self.construct(ty, Tag::Err, Some(input));
        self.transfer(&result, &value);
        self.br(&join);
        self.mark(&join);
        result
    }

    fn builtin(&mut self, builtin: Builtin, args: &[Value], ty: &Ty) -> Option<Value> {
        // Collection, byte, and initialized exchange targets own descriptors.
        // Their trusted implementation accesses the declared referent, never
        // interprets descriptor storage as the owner handle slot.
        let owner = args.first().and_then(|value| {
            let Ty::Reference { referent, .. } = &value.ty else {
                return None;
            };
            Some(Value {
                ptr: if value.ty.is_slice_reference() {
                    value.ptr.clone()
                } else {
                    self.load(value)
                },
                ty: *referent.clone(),
                storage: Storage::Borrowed,
            })
        });
        let projected = owner.map(|owner| {
            std::iter::once(owner)
                .chain(args[1..].iter().cloned())
                .collect::<Vec<_>>()
        });
        let args = projected.as_deref().unwrap_or(args);
        let swap = matches!(builtin, Builtin::Swap).then(|| {
            let Ty::Reference { referent, .. } = &args[1].ty else {
                unreachable!("swap reference input")
            };
            vec![
                args[0].clone(),
                Value {
                    ptr: self.load(&args[1]),
                    ty: *referent.clone(),
                    storage: Storage::Borrowed,
                },
            ]
        });
        let args = swap.as_deref().unwrap_or(args);
        Some(match builtin {
            Builtin::Trap(kind) => {
                self.trap(match kind {
                    crate::ir::TrapKind::Precondition => 12,
                    crate::ir::TrapKind::OutOfMemory => 13,
                    crate::ir::TrapKind::CapacityOverflow => 14,
                });
                return None;
            }
            Builtin::Replace => {
                // Raw relocation is atomic: no destructor or fallible operation
                // occurs between displacing the old value and installing the new.
                let old = self.copy_value(&args[0]);
                self.transfer(&args[0], &args[1]);
                old
            }
            Builtin::Swap => {
                let old = self.copy_value(&args[0]);
                let right = self.load(&args[1]);
                let llvm = self.module.llvm(&args[0].ty);
                self.store_raw(&args[0].ptr, &right, &llvm);
                self.transfer(&args[1], &old);
                self.unit()
            }
            Builtin::PrimitiveAssign(operator) => {
                let [target, right] = args else {
                    unreachable!("primitive update operands")
                };
                let old = self.load(target);
                let rhs = self.load(right);
                let updated = self.eager_binary(operator, (&target.ty, &right.ty), &old, &rhs);
                self.store_raw(&target.ptr, &updated, &self.module.llvm(&target.ty));
                self.unit()
            }
            Builtin::Integer { operation, policy } => self.integer_method(operation, policy, args),
            Builtin::MulAdd => {
                let llvm = self.module.llvm(ty);
                let a = self.load(&args[0]);
                let b = self.load(&args[1]);
                let c = self.load(&args[2]);
                let value = self.op(format!(
                    "llvm.intr.fma({a}, {b}, {c}) : ({llvm}, {llvm}, {llvm}) -> {llvm}"
                ));
                self.materialize(ty, &value)
            }
            Builtin::NumericConversion {
                destination,
                policy,
            } => self.numeric_conversion(destination, policy, &args[0]),
            Builtin::Bytes => {
                let handle = self.rt("k_rt_bytes_new", &[], Some(PTR)).unwrap();
                self.materialize(ty, &handle)
            }
            Builtin::List => {
                let handle = self.rt("k_rt_list_new", &[], Some(PTR)).unwrap();
                self.materialize(ty, &handle)
            }
            Builtin::ArgumentCount => {
                let count = self
                    .rt("k_rt_argument_count", &[("%ctx", PTR)], Some("i64"))
                    .unwrap();
                self.materialize(ty, &count)
            }
            Builtin::Argument | Builtin::ReadFile | Builtin::ReadStdin => {
                // Raw ABI output storage: ownership enters the Result only on
                // success. There is no independent owner or cleanup flag here.
                let out = self.alloca(PTR, 8);
                let status = if matches!(builtin, Builtin::Argument) {
                    let index = self.load(&args[0]);
                    self.rt(
                        "k_rt_argument",
                        &[("%ctx", PTR), (&index, "i64"), (&out, PTR)],
                        Some("i64"),
                    )
                    .unwrap()
                } else if matches!(builtin, Builtin::ReadStdin) {
                    let limit = self.load(&args[0]);
                    self.rt(
                        "k_rt_read_stdin",
                        &[(&limit, "i64"), (&out, PTR)],
                        Some("i64"),
                    )
                    .unwrap()
                } else {
                    let (data, length) = self.descriptor(&args[0]);
                    let limit = self.load(&args[1]);
                    self.rt(
                        "k_rt_read_file",
                        &[(&data, PTR), (&length, "i64"), (&limit, "i64"), (&out, PTR)],
                        Some("i64"),
                    )
                    .unwrap()
                };
                self.runtime_result(&status, Some((&out, PTR)), ty)
            }
            Builtin::StdinReadInto => {
                let (data, length) = self.descriptor(&args[0]);
                let out = self.alloca("i64", 8);
                let status = self
                    .rt(
                        "k_rt_stdin_read_into",
                        &[(&data, PTR), (&length, "i64"), (&out, PTR)],
                        Some("i64"),
                    )
                    .unwrap();
                self.runtime_result(&status, Some((&out, "i64")), ty)
            }
            Builtin::StdoutWriteInt | Builtin::StderrWriteInt => {
                let stream = self.constant(i64::from(matches!(builtin, Builtin::StderrWriteInt)));
                let value = self.load(&args[0]);
                let status = self
                    .rt(
                        "k_rt_write_standard_int",
                        &[(&stream, "i64"), (&value, "i64")],
                        Some("i64"),
                    )
                    .unwrap();
                self.runtime_result(&status, None, ty)
            }
            Builtin::StdoutWriteAll | Builtin::StderrWriteAll => {
                let (data, length) = self.descriptor(&args[0]);
                let stream = self.constant(i64::from(matches!(builtin, Builtin::StderrWriteAll)));
                let status = self
                    .rt(
                        "k_rt_write_standard",
                        &[(&stream, "i64"), (&data, PTR), (&length, "i64")],
                        Some("i64"),
                    )
                    .unwrap();
                self.runtime_result(&status, None, ty)
            }
            Builtin::PrintView
            | Builtin::PrintI64
            | Builtin::PrintU64
            | Builtin::PrintInt
            | Builtin::PrintUint => {
                let status = if matches!(builtin, Builtin::PrintView) {
                    let (data, length) = self.descriptor(&args[0]);
                    self.rt(
                        "k_rt_print_view",
                        &[(&data, PTR), (&length, "i64")],
                        Some("i64"),
                    )
                    .unwrap()
                } else {
                    let value = self.load(&args[0]);
                    let name = if matches!(builtin, Builtin::PrintI64 | Builtin::PrintInt) {
                        "k_rt_print_i64"
                    } else {
                        "k_rt_print_u64"
                    };
                    self.rt(name, &[(&value, "i64")], Some("i64")).unwrap()
                };
                self.runtime_result(&status, None, ty)
            }
            Builtin::Len => {
                let length = if matches!(
                    args[0].ty,
                    Ty::ByteView(_) | Ty::TextView(_) | Ty::Slice(_) | Ty::Array(..)
                ) {
                    self.descriptor(&args[0]).1
                } else if let Some((_, length)) = self.frozen_descriptor(&args[0]) {
                    length.clone()
                } else {
                    let handle = self.load(&args[0]);
                    let name = if args[0].ty == Ty::Bytes {
                        "k_rt_bytes_len"
                    } else {
                        "k_rt_list_len"
                    };
                    self.rt(name, &[(&handle, PTR)], Some("i64")).unwrap()
                };
                self.materialize(ty, &length)
            }
            Builtin::ByteAt => {
                let index = self.load(&args[1]);
                let (data, length) = self.descriptor(&args[0]);
                // An unsigned comparison rejects negative native indexes too,
                // because every valid length fits int.MAX. Check before any address.
                let invalid = self.cmp("uge", &index, &length);
                self.trap_if(&invalid, 2);
                let address = self.op(format!(
                    "llvm.getelementptr inbounds {data}[{index}] : ({PTR}, i64) -> {PTR}, i8"
                ));
                let byte = self.load_raw(&address, "i8");
                self.materialize(ty, &byte)
            }
            Builtin::View | Builtin::ViewMut | Builtin::AsBytes => {
                let (data, len) = self.descriptor(&args[0]);
                self.view(&data, &len, ty)
            }
            Builtin::TrustedTextView => {
                let (data, len) = self.descriptor(&args[0]);
                self.view(&data, &len, ty)
            }
            Builtin::FrozenTextView => {
                let handle = self.load(&args[0]);
                let data = self
                    .rt("k_rt_text_data", &[(&handle, PTR)], Some(PTR))
                    .unwrap();
                let start = self.load(&args[1]);
                let len = self.load(&args[2]);
                // std.text maintains the span within this backing. An
                // unallocated empty Text supplies null with offset zero.
                let data = self.op(format!(
                    "llvm.getelementptr {data}[{start}] : ({PTR}, i64) -> {PTR}, i8"
                ));
                self.view(&data, &len, ty)
            }
            Builtin::FrozenTextLen => {
                let handle = self.load(&args[0]);
                let len = self
                    .rt("k_rt_text_len", &[(&handle, PTR)], Some("i64"))
                    .unwrap();
                self.materialize(ty, &len)
            }
            Builtin::EmptyTextBacking => {
                let null = self.op(format!("llvm.mlir.zero : {PTR}"));
                self.materialize(ty, &null)
            }
            Builtin::ShareTextBacking => {
                let handle = self.load(&args[0]);
                let shared = self
                    .rt("k_rt_text_share", &[(&handle, PTR)], Some(PTR))
                    .unwrap();
                self.materialize(ty, &shared)
            }
            Builtin::FreezeTextBacking | Builtin::RecoverTextBytes => {
                let name = if matches!(builtin, Builtin::FreezeTextBacking) {
                    "k_rt_text_freeze"
                } else {
                    "k_rt_text_recover_bytes"
                };
                self.text_owner_conversion(name, &args[0], ty)
            }
            Builtin::TryExtendBytes => {
                let (data, len) = self.descriptor(&args[1]);
                let status = self
                    .rt(
                        "k_rt_bytes_try_extend",
                        &[(&args[0].ptr, PTR), (&data, PTR), (&len, "i64")],
                        Some("i64"),
                    )
                    .unwrap();
                self.materialize(ty, &status)
            }
            Builtin::TryAppendTextWithin => {
                let start = self.load(&args[1]);
                let end = self.load(&args[2]);
                let status = self
                    .rt(
                        "k_rt_bytes_try_extend_within",
                        &[(&args[0].ptr, PTR), (&start, "i64"), (&end, "i64")],
                        Some("i64"),
                    )
                    .unwrap();
                self.materialize(ty, &status)
            }
            Builtin::TryReserveBytes => {
                let (site, length) = self.location();
                let additional = self.load(&args[1]);
                let status = self
                    .rt(
                        "k_rt_bytes_try_reserve",
                        &[
                            (&args[0].ptr, PTR),
                            (&additional, "i64"),
                            (&site, PTR),
                            (&length, "i64"),
                        ],
                        Some("i64"),
                    )
                    .unwrap();
                self.materialize(ty, &status)
            }
            Builtin::ValidateText => self.validate_text(&args[0], ty),
            Builtin::CountScalars => {
                let (data, len) = self.descriptor(&args[0]);
                let count = self
                    .rt(
                        "k_rt_text_count_scalars",
                        &[(&data, PTR), (&len, "i64")],
                        Some("i64"),
                    )
                    .unwrap();
                self.materialize(ty, &count)
            }
            Builtin::SplitAtMut => self.split_at_mut(args, ty),
            Builtin::Slice | Builtin::TrySlice | Builtin::TrySliceElements => {
                self.slice_view(args, ty, !matches!(builtin, Builtin::Slice))
            }
            Builtin::TryPushBytes => {
                let byte = self.load(&args[1]);
                let status = self
                    .rt(
                        "k_rt_bytes_try_push",
                        &[(&args[0].ptr, PTR), (&byte, "i8")],
                        Some("i64"),
                    )
                    .unwrap();
                self.materialize(ty, &status)
            }
            Builtin::ListOperation(crate::ir::ListOperation::Pop { some, none, front }) => {
                self.list_pop(&args[0], ty, some, none, front)
            }
            Builtin::ListOperation(crate::ir::ListOperation::Clear) => {
                let handle = self.load(&args[0]);
                self.rt("k_rt_list_clear", &[(&handle, PTR)], None);
                self.unit()
            }
            Builtin::ListOperation(crate::ir::ListOperation::Remove { swap }) => {
                let (location, len) = self.location();
                let handle = self.load(&args[0]);
                let at = self.load(&args[1]);
                let output = self.slot(ty, true);
                let swap = self.constant(i64::from(swap));
                self.rt(
                    "k_rt_list_remove",
                    &[
                        (&handle, PTR),
                        (&at, "i64"),
                        (&output.ptr, PTR),
                        (&swap, "i64"),
                        (&location, PTR),
                        (&len, "i64"),
                    ],
                    None,
                );
                self.initialized(&output, true);
                output
            }
            Builtin::ListOperation(operation) => {
                use crate::ir::ListOperation;
                let (site, length) = self.location();
                let Ty::List(item) = &args[0].ty else {
                    unreachable!("checked list insertion")
                };
                let id = self.module.ty(item);
                let layout = &self.module.types.entries[id];
                let (size, align) = (layout.size, layout.align);
                let size = self.constant(size as i64);
                let align = self.constant(align as i64);
                let drop = if !self.module.program.needs_drop(item) {
                    self.op(format!("llvm.mlir.zero : {PTR}"))
                } else {
                    self.op(format!("llvm.mlir.addressof @k_drop_{id} : {PTR}"))
                };
                let (native, operand, operand_type) = match operation {
                    ListOperation::Reserve | ListOperation::TryReserve(_) => {
                        ("k_rt_list_try_reserve", self.load(&args[1]), "i64")
                    }
                    ListOperation::Push | ListOperation::TryPush { .. } => {
                        ("k_rt_list_try_push", args[1].ptr.clone(), PTR)
                    }
                    ListOperation::Pop { .. }
                    | ListOperation::Clear
                    | ListOperation::Remove { .. } => {
                        unreachable!("extraction and clear lowered separately")
                    }
                };
                let status = self
                    .rt(
                        native,
                        &[
                            (&args[0].ptr, PTR),
                            ("%ctx", PTR),
                            (&size, "i64"),
                            (&align, "i64"),
                            (&drop, PTR),
                            (&operand, operand_type),
                            (&site, PTR),
                            (&length, "i64"),
                        ],
                        Some("i64"),
                    )
                    .unwrap();
                match operation {
                    ListOperation::Pop { .. }
                    | ListOperation::Clear
                    | ListOperation::Remove { .. } => {
                        unreachable!("extraction and clear lowered separately")
                    }
                    ListOperation::TryReserve(allocation) => {
                        self.list_try_result(&status, allocation, None, &args[1], ty)
                    }
                    ListOperation::TryPush {
                        allocation,
                        item,
                        error,
                    } => {
                        self.list_try_result(&status, allocation, Some((item, error)), &args[1], ty)
                    }
                    ListOperation::Reserve | ListOperation::Push => {
                        let zero = self.constant(0);
                        let success = self.cmp("eq", &status, &zero);
                        let done = self.label();
                        let fatal = self.label();
                        self.cond(&success, &done, &fatal);
                        self.mark(&fatal);
                        let one = self.constant(1);
                        let refused = self.cmp("eq", &status, &one);
                        let oom = self.constant(13);
                        let overflow = self.constant(14);
                        let code =
                            self.op(format!("arith.select {refused}, {oom}, {overflow} : i64"));
                        self.rt(
                            "k_rt_trap",
                            &[(&code, "i64"), (&site, PTR), (&length, "i64")],
                            None,
                        );
                        self.line("llvm.unreachable");
                        self.mark(&done);
                        if operation == ListOperation::Push {
                            self.initialized(&args[1], false);
                        }
                        self.unit()
                    }
                }
            }
            Builtin::Set => {
                let (site, length) = self.location();
                let handle = self.load(&args[0]);
                let index = self.load(&args[1]);
                let byte = self.load(&args[2]);
                self.rt(
                    "k_rt_bytes_set",
                    &[
                        (&handle, PTR),
                        (&index, "i64"),
                        (&byte, "i8"),
                        (&site, PTR),
                        (&length, "i64"),
                    ],
                    None,
                );
                self.unit()
            }
        })
    }
    fn drop_function(module: &'m mut Module<'p>, id: usize) -> String {
        let ty = module.types.entries[id].ty.clone();
        let mut this = Self::new(module, Ty::Unit);
        this.drop_at(&ty, "%slot");
        if this.module.program.inhabited(&ty) {
            this.line("llvm.return");
        }
        format!(
            "  llvm.func internal @k_drop_{id}(%ctx: {PTR}, %slot: {PTR}) {{\n{}{}  }}\n",
            this.entry, this.code
        )
    }
    fn drop_at(&mut self, ty: &Ty, ptr: &str) {
        if !self.module.program.inhabited(ty) {
            self.line("llvm.unreachable");
            return;
        }
        if !self.module.program.needs_drop(ty) {
            return;
        }
        let schema = self.module.program.destruction(ty);
        if let Some(declaration) = schema.hook {
            let function = self.module.instances.destructor(declaration, ty);
            let signature = &self.module.instances.functions[function].signature;
            assert_eq!(signature.params.len(), 1, "checked Drop receiver arity");
            let receiver = signature.params[0].ty.clone();
            assert!(
                matches!(
                    &receiver,
                    Ty::Reference { access: crate::ir::loans::Access::Exclusive, referent, .. }
                        if referent.physical() == ty.physical()
                ),
                "Drop receives a descriptor to this exact dying type"
            );
            assert_eq!(signature.result, Ty::Unit);
            let argument = self.module.llvm(&receiver);
            let unit = self.module.llvm(&Ty::Unit);
            // The dying storage address IS the reference value, not a slot
            // containing one. The ordinary owned entry creates that slot.
            self.rt(
                &format!("k_fn_{function}"),
                &[("%ctx", PTR), (ptr, &argument)],
                Some(&unit),
            );
        }
        match schema.contents {
            contents @ (DestructionContents::Bytes
            | DestructionContents::TextBacking
            | DestructionContents::Elements(_)) => {
                let name = match contents {
                    DestructionContents::Bytes => "k_rt_bytes_drop",
                    DestructionContents::TextBacking => "k_rt_text_drop",
                    DestructionContents::Elements(_) => "k_rt_list_drop",
                    _ => unreachable!(),
                };
                let handle = self.load_raw(ptr, PTR);
                self.rt(name, &[(&handle, PTR)], None);
            }
            DestructionContents::Fields(fields) => {
                let layout = self.module.ty(ty);
                let offsets = self.module.types.entries[layout].offsets.clone();
                for (field, offset) in fields.iter().zip(offsets) {
                    if self.module.program.needs_drop(field) {
                        let ptr = self.offset(ptr, offset);
                        let id = self.module.ty(field);
                        self.rt(&format!("k_drop_{id}"), &[("%ctx", PTR), (&ptr, PTR)], None);
                    }
                }
            }
            DestructionContents::Variants(payloads) => self.drop_variants(ptr, &payloads),
            DestructionContents::None => unreachable!("affine storage type"),
        }
    }
    fn drop_variants(&mut self, ptr: &str, payloads: &[Option<Ty>]) {
        let tag = self.load_raw(ptr, "i64");
        let done = self.label();
        for (index, payload) in payloads.iter().enumerate() {
            if payload
                .as_ref()
                .is_some_and(|ty| !self.module.program.inhabited(ty))
            {
                continue;
            }
            let selected = self.label();
            let next = self.label();
            let number = self.constant(index as i64);
            let test = self.cmp("eq", &tag, &number);
            self.cond(&test, &selected, &next);
            self.mark(&selected);
            if let Some(ty) = payload
                && self.module.program.needs_drop(ty)
            {
                let ptr = self.offset(ptr, 8);
                let id = self.module.ty(ty);
                self.rt(&format!("k_drop_{id}"), &[("%ctx", PTR), (&ptr, PTR)], None);
            }
            self.br(&done);
            self.mark(&next);
        }
        self.line("llvm.unreachable");
        self.mark(&done);
    }
}

const RUNTIME: &str = "  llvm.func @k_rt_init()
  llvm.func @k_rt_argument_count(!llvm.ptr) -> i64
  llvm.func @k_rt_argument(!llvm.ptr, i64, !llvm.ptr) -> i64
  llvm.func @k_rt_read_stdin(i64, !llvm.ptr) -> i64
  llvm.func @k_rt_stdin_read_into(!llvm.ptr, i64, !llvm.ptr) -> i64
  llvm.func @k_rt_read_file(!llvm.ptr, i64, i64, !llvm.ptr) -> i64
  llvm.func @k_rt_print_view(!llvm.ptr, i64) -> i64
  llvm.func @k_rt_write_standard(i64, !llvm.ptr, i64) -> i64
  llvm.func @k_rt_write_standard_int(i64, i64) -> i64
  llvm.func @k_rt_print_i64(i64) -> i64
  llvm.func @k_rt_print_u64(i64) -> i64
  llvm.func @k_rt_entry_error(!llvm.ptr, i64)
  llvm.func @k_rt_trap(i64, !llvm.ptr, i64)
  llvm.func @k_rt_bytes_new() -> !llvm.ptr
  llvm.func @k_rt_bytes_try_reserve(!llvm.ptr, i64, !llvm.ptr, i64) -> i64
  llvm.func @k_rt_bytes_try_extend(!llvm.ptr, !llvm.ptr, i64) -> i64
  llvm.func @k_rt_bytes_try_extend_within(!llvm.ptr, i64, i64) -> i64
  llvm.func @k_rt_bytes_try_push(!llvm.ptr, i8) -> i64
  llvm.func @k_rt_bytes_drop(!llvm.ptr)
  llvm.func @k_rt_bytes_len(!llvm.ptr) -> i64
  llvm.func @k_rt_text_freeze(!llvm.ptr, !llvm.ptr) -> i64
  llvm.func @k_rt_text_share(!llvm.ptr) -> !llvm.ptr
  llvm.func @k_rt_text_recover_bytes(!llvm.ptr, !llvm.ptr) -> i64
  llvm.func @k_rt_text_drop(!llvm.ptr)
  llvm.func @k_rt_text_len(!llvm.ptr) -> i64
  llvm.func @k_rt_text_data(!llvm.ptr) -> !llvm.ptr
  llvm.func @k_rt_text_validate(!llvm.ptr, i64) -> i64
  llvm.func @k_rt_text_count_scalars(!llvm.ptr, i64) -> i64
  llvm.func @k_rt_bytes_data(!llvm.ptr) -> !llvm.ptr
  llvm.func @k_rt_bytes_set(!llvm.ptr, i64, i8, !llvm.ptr, i64)
  llvm.func @k_rt_slice_status(i64, i64, i64) -> i64
  llvm.func @k_rt_text_slice_status(!llvm.ptr, i64, i64, i64) -> i64
  llvm.func @k_rt_list_new() -> !llvm.ptr
  llvm.func @k_rt_list_try_push(!llvm.ptr, !llvm.ptr, i64, i64, !llvm.ptr, !llvm.ptr, !llvm.ptr, i64) -> i64
  llvm.func @k_rt_list_try_reserve(!llvm.ptr, !llvm.ptr, i64, i64, !llvm.ptr, i64, !llvm.ptr, i64) -> i64
  llvm.func @k_rt_list_pop(!llvm.ptr, !llvm.ptr) -> i64
  llvm.func @k_rt_list_pop_front(!llvm.ptr, !llvm.ptr) -> i64
  llvm.func @k_rt_list_clear(!llvm.ptr)
  llvm.func @k_rt_list_remove(!llvm.ptr, i64, !llvm.ptr, i64, !llvm.ptr, i64)
  llvm.func @k_rt_list_at(!llvm.ptr, i64, !llvm.ptr, i64) -> !llvm.ptr
  llvm.func @k_rt_list_len(!llvm.ptr) -> i64
  llvm.func @k_rt_list_data(!llvm.ptr, i64) -> !llvm.ptr
  llvm.func @k_rt_list_drop(!llvm.ptr)
";
