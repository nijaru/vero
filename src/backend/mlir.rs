//! Textual LLVM-dialect lowering. Source lookup is limited to trap locations.

mod arena;
mod builtins;
mod debug;
mod drop;
mod erasure;
mod ffi;
mod hash;
mod io;
mod list;
mod map;
mod numeric;
mod pool;
mod scope;
mod set;
mod sync;
mod sync_chan;
mod table;
mod text;
mod time;

use super::layout::{self, RANGE, UNIT, VIEW};
use crate::checked::{
    Acquisition, BinaryOp, CallTarget, CheckedArgument, CheckedArm, CheckedBlock, CheckedCondition,
    CheckedExpr, CheckedExprKind as Expr, CheckedLocal, CheckedLoopHead, CheckedParam,
    CheckedPattern, CheckedPatternKind as Pattern, CheckedPlace, CheckedProgram, CheckedStmt,
    CleanupStep, Constant, DeferId, Exit, ExprId, FnId, LocalId, LoopId, ParamIntent, PoolKind,
    Projection, Type, UnaryOp, VariantId,
};
use crate::diag::{DiagClass, Diagnostic, Result, SourceMap, Span};
use crate::lower::NativeProgram;
use drop::Temporary;
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

pub(super) enum Entry<'a> {
    Executable(FnId),
    Library,
    Tests(&'a [usize]),
}

pub(super) fn lower(
    native: &NativeProgram,
    sources: &SourceMap,
    entry: Entry<'_>,
    triple: &str,
    data_layout: &str,
) -> Result<String> {
    lower_with_ffi(native, sources, entry, triple, data_layout).map(|(mlir, _)| mlir)
}

pub(super) fn lower_with_ffi(
    native: &NativeProgram,
    sources: &SourceMap,
    entry: Entry<'_>,
    triple: &str,
    data_layout: &str,
) -> Result<(String, String)> {
    let program = &native.checked;
    let mut module = Module {
        program,
        drop_hooks: &native.drop_hooks,
        drop_ids: BTreeMap::new(),
        drop_worklist: Vec::new(),
        unsupported_drop: None,
        sources,
        globals: BTreeMap::new(),
        functions: String::new(),
        oversized: Cell::new(false),
        alloc_zeroed: false,
        box_zst: BTreeSet::new(),
        table_zst: false,
        arena_runtime: false,
        sync_runtime: false,
        hosted_sync_runtime: false,
        scope_runtime: false,
        affinity_runtime: false,
        task_entries: BTreeMap::new(),
        time_runtime: false,
        uses_pool_identity: false,
        io_runtime: false,
        ffi: ffi::Foreign::default(),
    };
    for (index, function) in program.functions.iter().enumerate() {
        use crate::checked::FunctionBoundary;
        match function.boundary {
            FunctionBoundary::CImport => continue,
            FunctionBoundary::CExport => module.export_c(FnId(index)),
            _ => {}
        }
        if function.accessor.is_some() {
            continue; // Activated inline at a checked projection site, never called by ABI.
        }
        let ret = function.call_type();
        let mut emitter = Function::new(&mut module, ret);
        emitter.locals(&function.locals, &function.params, &function.once_captures);
        emitter.block(&function.body);
        let linkage = if function.is_pub && !function.is_builtin && matches!(entry, Entry::Library)
        {
            ""
        } else {
            "internal "
        };
        emitter.finish(&format!("{linkage}@vero_fn_{index}"), &function.params);
    }
    match entry {
        Entry::Executable(id) => module.main(id),
        Entry::Library => {}
        Entry::Tests(tests) => module.test_harness(tests),
    }
    let mut erasure_globals = String::new();
    module.emit_vtables(&native.vtables, &mut erasure_globals);
    module.emit_drop_glue();
    if let Some(diagnostic) = module.unsupported_drop {
        return Err(diagnostic);
    }
    if module.oversized.get() {
        return Err(Diagnostic::new(
            "V0607",
            DiagClass::ImplementationLimit,
            "native layout exceeds the addressable object size",
        ));
    }
    let mut text = format!(
        "module attributes {{llvm.target_triple = {triple:?}, llvm.data_layout = {data_layout:?}}} {{\n"
    );
    text.push_str(
        r#"  llvm.func @__vero_trap(!llvm.ptr, i64, !llvm.ptr, i64, i64, i64)
  llvm.func @__vero_test_confirm(i32, !llvm.ptr, i64)
  llvm.func @__vero_test_index() -> i64
  llvm.func @__vero_compare_bytes(!llvm.ptr, i64, !llvm.ptr, i64) -> i32
  llvm.func @__vero_str_boundary(!llvm.ptr, i64, i64) -> i32
  llvm.func @__vero_dealloc(!llvm.ptr, i64, i64)
  llvm.func @__vero_hash_write(!llvm.ptr, !llvm.ptr, i64)
  llvm.func @__vero_debug_new() -> !llvm.ptr
  llvm.func @__vero_debug_append(!llvm.ptr, !llvm.ptr, i64)
  llvm.func @__vero_debug_str(!llvm.ptr, !llvm.ptr, i64)
  llvm.func @__vero_debug_u64(!llvm.ptr, i64, i32)
  llvm.func @__vero_debug_f64(!llvm.ptr, f64, i32)
  llvm.func @__vero_debug_finish(!llvm.ptr, i32)
"#,
    );
    text.push_str(text::DECLARATIONS);
    if module.arena_runtime {
        text.push_str(
            r#"  llvm.func @__vero_arena_new(i64) -> !llvm.ptr
  llvm.func @__vero_arena_alloc(!llvm.ptr, i64, i64) -> !llvm.ptr
  llvm.func @__vero_arena_reset(!llvm.ptr)
  llvm.func @__vero_arena_free(!llvm.ptr)
"#,
        );
    }
    if module.alloc_zeroed {
        text.push_str("  llvm.func @__vero_alloc_zeroed(i64, i64) -> !llvm.ptr\n");
    }
    if module.io_runtime {
        text.push_str(io::DECLARATIONS);
    }
    if module.sync_runtime {
        text.push_str(sync::RUNTIME);
    }
    if module.hosted_sync_runtime {
        text.push_str(sync_chan::RUNTIME);
    }
    if module.scope_runtime {
        text.push_str(scope::RUNTIME);
    }
    if module.affinity_runtime {
        text.push_str(scope::AFFINITY_RUNTIME);
    }
    if module.time_runtime {
        text.push_str(time::RUNTIME);
    }
    if module.uses_pool_identity {
        text.push_str("  llvm.func @__vero_pool_next_id() -> i32\n");
    }
    if module.table_zst {
        text.push_str(
            "  llvm.mlir.global private @table_zst(0 : i64) {alignment = 8 : i64} : i64\n",
        );
    }
    text.push_str(&erasure_globals);
    module.emit_box_zst(&mut text);
    let mut globals = module.globals.into_iter().collect::<Vec<_>>();
    globals.sort_unstable_by_key(|(_, index)| *index);
    for (bytes, index) in globals {
        write!(
            text,
            "  llvm.mlir.global private constant @bytes_{index}(\""
        )
        .unwrap();
        for byte in &bytes {
            write!(text, "\\{byte:02X}").unwrap();
        }
        writeln!(text, "\") : !llvm.array<{} x i8>", bytes.len()).unwrap();
    }
    for declaration in module.ffi.declarations.values() {
        text.push_str(declaration);
    }
    text.push_str(&module.functions);
    text.push_str("}\n");
    Ok((text, module.ffi.c_source()))
}

struct Module<'p> {
    program: &'p CheckedProgram,
    drop_hooks: &'p BTreeMap<Type, FnId>,
    drop_ids: BTreeMap<Type, Option<usize>>,
    drop_worklist: Vec<Type>,
    unsupported_drop: Option<Diagnostic>,
    sources: &'p SourceMap,
    globals: BTreeMap<Vec<u8>, usize>,
    functions: String,
    oversized: Cell<bool>,
    alloc_zeroed: bool,
    box_zst: BTreeSet<u64>,
    table_zst: bool,
    arena_runtime: bool,
    sync_runtime: bool,
    hosted_sync_runtime: bool,
    scope_runtime: bool,
    affinity_runtime: bool,
    task_entries: BTreeMap<(FnId, Type), usize>,
    time_runtime: bool,
    uses_pool_identity: bool,
    io_runtime: bool,
    ffi: ffi::Foreign,
}

#[derive(Clone)]
struct Value {
    name: String,
    ir: String,
}

#[derive(Clone)]
struct LoopTarget {
    next: usize,
    end: usize,
    result: Option<Value>,
    temporary_depth: usize,
}

struct Function<'m, 'p> {
    module: &'m mut Module<'p>,
    ret: Type,
    next_value: usize,
    next_label: usize,
    live: bool,
    incoming: BTreeSet<usize>,
    prologue: String,
    code: String,
    frame: Frame<'p>,
}

#[derive(Default)]
struct Frame<'p> {
    locals: Vec<Value>,
    local_types: &'p [CheckedLocal],
    indirect_slots: BTreeSet<crate::checked::LocalId>,
    defers: BTreeMap<DeferId, &'p CheckedExpr>,
    loops: BTreeMap<LoopId, LoopTarget>,
    suspension: Option<Suspension>,
    projections: Vec<ProjectionContinuation>,
    live_flags: Vec<Option<Value>>,
    temporaries: Vec<Temporary>,
    guard_inputs: BTreeMap<ExprId, std::ops::Range<usize>>,
    cancel_contexts: BTreeMap<ExprId, Value>,
}

struct PatternInput {
    value: Value,
    borrowed: Option<Value>,
    owned: Option<Value>,
    temporary: Option<usize>,
}
struct Suspension {
    binding_ptr: Value,
    body: usize,
    site_selector: Value,
    sites: Vec<usize>,
    finished: usize,
}

struct ProjectionContinuation {
    binding: crate::checked::LocalId,
    selector: Value,
    resume: usize,
    arg_temporaries: std::ops::Range<usize>,
    // Each ordinary early exit has a static continuation containing the
    // remainder of that exit's checked cleanup and its original transfer.
    early: Vec<usize>,
}

fn abi_type(ir: &str) -> Option<&str> {
    (ir != UNIT).then_some(ir)
}

fn indirect(param: &CheckedParam) -> bool {
    !matches!(param.ty, Type::Dyn(_))
        && (param.intent == ParamIntent::Mut
            || (param.intent == ParamIntent::Read
                && matches!(
                    param.ty,
                    Type::Array { .. }
                        | Type::Sync(crate::checked::SyncKind::Atomic, _)
                        | Type::Tuple(_)
                        | Type::Struct(..)
                        | Type::Enum(..)
                        | Type::Option(_)
                        | Type::Result { .. }
                        | Type::Map { .. }
                        | Type::Table(crate::checked::TableKind::Owned, _)
                        | Type::Pool(PoolKind::Pool, _)
                        | Type::List(_)
                        | Type::Box(_)
                        | Type::Scope
                        | Type::Arena
                )))
}

fn parameter_abi(program: &CheckedProgram, param: &CheckedParam) -> String {
    if indirect(param) {
        "!llvm.ptr".into()
    } else {
        layout::of(program, &param.ty).ir
    }
}

impl<'m, 'p> Function<'m, 'p> {
    fn new(module: &'m mut Module<'p>, ret: Type) -> Self {
        Self {
            module,
            ret,
            next_value: 0,
            next_label: 0,
            live: true,
            incoming: BTreeSet::new(),
            prologue: String::new(),
            code: String::new(),
            frame: Frame::default(),
        }
    }

    fn finish(self, symbol: &str, params: &[CheckedParam]) {
        let args = params
            .iter()
            .enumerate()
            .map(|(i, p)| format!("%arg{i}: {}", parameter_abi(self.module.program, p)))
            .collect::<Vec<_>>()
            .join(", ");
        self.finish_abi(symbol, &args);
    }

    fn allocate_locals(&mut self, locals: &'p [CheckedLocal]) {
        self.frame.local_types = locals;
        self.frame.live_flags = locals
            .iter()
            .enumerate()
            .map(|(index, local)| {
                (!local.borrowed
                    && !self
                        .frame
                        .indirect_slots
                        .contains(&crate::checked::LocalId(index))
                    && self.module.drop_id(&local.ty).is_some())
                .then(|| self.flag())
            })
            .collect();
        for (index, local) in locals.iter().enumerate() {
            let ir = if local.borrowed
                || self
                    .frame
                    .indirect_slots
                    .contains(&crate::checked::LocalId(index))
            {
                "!llvm.ptr".into()
            } else {
                self.ty(&local.ty)
            };
            let slot = self.slot(&ir);
            self.frame.locals.push(slot);
        }
    }

    fn locals(
        &mut self,
        locals: &'p [CheckedLocal],
        params: &[CheckedParam],
        once_captures: &[crate::checked::LocalId],
    ) {
        self.allocate_locals(locals);
        for (i, param) in params.iter().enumerate() {
            let arg = Value {
                name: format!("%arg{i}"),
                ir: parameter_abi(self.module.program, param),
            };
            if indirect(param) {
                self.frame.locals[param.local.0] = arg;
            } else {
                self.store(&self.frame.locals[param.local.0].clone(), &arg);
            }
        }
        for param in params {
            if param.intent != ParamIntent::Take && !once_captures.contains(&param.local) {
                self.frame.live_flags[param.local.0] = None;
            } else {
                self.set_local_live(param.local, true);
            }
        }
    }

    fn ty(&self, ty: &Type) -> String {
        let layout = layout::of(self.module.program, ty);
        if layout.size > i64::MAX as u64 {
            self.module.oversized.set(true);
        }
        layout.ir
    }

    fn name(&mut self) -> String {
        let id = self.next_value;
        self.next_value += 1;
        format!("%v{id}")
    }

    fn emit(&mut self, op: impl std::fmt::Display) {
        assert!(self.live);
        writeln!(self.code, "    {op}").unwrap();
    }

    fn value(&mut self, ir: &str, op: impl std::fmt::Display) -> Value {
        let name = self.name();
        self.emit(format_args!("{name} = {op}"));
        Value {
            name,
            ir: ir.into(),
        }
    }

    fn slot(&mut self, ir: &str) -> Value {
        let count = self.name();
        let ptr = self.name();
        writeln!(
            self.prologue,
            "    {count} = llvm.mlir.constant(1 : i64) : i64"
        )
        .unwrap();
        writeln!(
            self.prologue,
            "    {ptr} = llvm.alloca {count} x {ir} : (i64) -> !llvm.ptr"
        )
        .unwrap();
        Value {
            name: ptr,
            ir: "!llvm.ptr".into(),
        }
    }

    fn store(&mut self, ptr: &Value, value: &Value) {
        self.emit(format_args!(
            "llvm.store {}, {} : {}, !llvm.ptr",
            value.name, ptr.name, value.ir
        ));
    }

    fn load(&mut self, ptr: &Value, ir: &str) -> Value {
        self.value(
            ir,
            format_args!("llvm.load {} : !llvm.ptr -> {ir}", ptr.name),
        )
    }

    fn spill(&mut self, value: &Value) -> Value {
        let ptr = self.slot(&value.ir);
        self.store(&ptr, value);
        ptr
    }

    fn int(&mut self, ir: &str, n: impl std::fmt::Display) -> Value {
        self.value(ir, format_args!("llvm.mlir.constant({n} : {ir}) : {ir}"))
    }

    fn boolean(&mut self, value: bool) -> Value {
        self.int("i1", u8::from(value))
    }

    fn zero(&mut self, ir: &str) -> Value {
        self.value(ir, format_args!("llvm.mlir.zero : {ir}"))
    }

    fn unit(&mut self) -> Value {
        self.zero(UNIT)
    }

    fn extract(&mut self, aggregate: &Value, index: usize, ir: &str) -> Value {
        self.value(
            ir,
            format_args!(
                "llvm.extractvalue {}[{index}] : {}",
                aggregate.name, aggregate.ir
            ),
        )
    }

    fn insert(&mut self, aggregate: &Value, index: usize, field: &Value) -> Value {
        self.value(
            &aggregate.ir,
            format_args!(
                "llvm.insertvalue {}, {}[{index}] : {}",
                field.name, aggregate.name, aggregate.ir
            ),
        )
    }

    fn gep(&mut self, ptr: &Value, elem: &str, indices: &str, dynamic_types: &str) -> Value {
        self.value("!llvm.ptr", format_args!("llvm.getelementptr {}[{indices}] : (!llvm.ptr{dynamic_types}) -> !llvm.ptr, {elem}", ptr.name))
    }

    fn element_ptr(&mut self, ptr: &Value, elem: &str, index: &Value) -> Value {
        self.gep(ptr, elem, &index.name, &format!(", {}", index.ir))
    }

    fn bytes(&mut self, bytes: &[u8]) -> (Value, Value) {
        let index = self.module.globals.len();
        let index = *self.module.globals.entry(bytes.to_vec()).or_insert(index);
        let ptr = self.value(
            "!llvm.ptr",
            format_args!("llvm.mlir.addressof @bytes_{index} : !llvm.ptr"),
        );
        let len = self.int("i64", bytes.len());
        (ptr, len)
    }

    fn call(&mut self, symbol: &str, args: &[Value], ret: &str) -> Value {
        self.emit_call(&format!("@{symbol}"), "", args, ret)
    }

    fn emit_call(&mut self, callee: &str, pointer_abi: &str, args: &[Value], ret: &str) -> Value {
        let values = args
            .iter()
            .map(|value| value.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let types = args
            .iter()
            .map(|value| value.ir.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        if let Some(ret) = abi_type(ret) {
            self.value(
                ret,
                format_args!("llvm.call {callee}({values}) : {pointer_abi}({types}) -> {ret}"),
            )
        } else {
            self.emit(format_args!(
                "llvm.call {callee}({values}) : {pointer_abi}({types}) -> ()"
            ));
            self.unit()
        }
    }

    fn label(&mut self) -> usize {
        let label = self.next_label;
        self.next_label += 1;
        label
    }

    fn begin(&mut self, label: usize) -> bool {
        assert!(!self.live);
        self.live = self.incoming.contains(&label);
        if self.live {
            writeln!(self.code, "  ^bb{label}:").unwrap();
        }
        self.live
    }

    fn jump(&mut self, label: usize) {
        self.emit(format_args!("llvm.br ^bb{label}"));
        self.incoming.insert(label);
        self.live = false;
    }

    fn conditional(&mut self, condition: &Value, yes: usize, no: usize) {
        self.emit(format_args!(
            "llvm.cond_br {}, ^bb{yes}, ^bb{no}",
            condition.name
        ));
        self.incoming.extend([yes, no]);
        self.live = false;
    }

    fn unreachable(&mut self) {
        self.emit("llvm.unreachable");
        self.live = false;
    }

    fn ret(&mut self, value: &Value) {
        if abi_type(&value.ir).is_some() {
            self.emit(format_args!("llvm.return {} : {}", value.name, value.ir));
        } else {
            self.emit("llvm.return");
        }
        self.live = false;
    }

    fn trap(&mut self, span: Span, message: &str) {
        let (path, line, col) = if span.file.0 == u32::MAX {
            (b"<builtin>".as_slice(), 0, 0)
        } else {
            let source = self.module.sources.get(span.file);
            let (line, col) = source.position(span.start);
            (source.path.as_os_str().as_encoded_bytes(), line, col)
        };
        let (file, file_len) = self.bytes(path);
        let (msg, msg_len) = self.bytes(message.as_bytes());
        let line = self.int("i64", line);
        let col = self.int("i64", col);
        self.call(
            "__vero_trap",
            &[msg, msg_len, file, file_len, line, col],
            UNIT,
        );
        self.unreachable();
    }

    fn require(&mut self, valid: &Value, span: Span, message: &str) {
        let good = self.label();
        let bad = self.label();
        self.conditional(valid, good, bad);
        self.begin(bad);
        self.trap(span, message);
        self.begin(good);
    }

    fn view(&mut self, ptr: &Value, len: &Value) -> Value {
        let value = self.zero(VIEW);
        let value = self.insert(&value, 0, ptr);
        self.insert(&value, 1, len)
    }

    fn view_parts(&mut self, value: &Value) -> (Value, Value) {
        (
            self.extract(value, 0, "!llvm.ptr"),
            self.extract(value, 1, "i64"),
        )
    }

    fn tag_is(&mut self, value: &Value, variant: VariantId) -> Value {
        let actual = self.extract(value, 0, "i32");
        let expected = self.int("i32", layout::tag(variant));
        self.icmp("eq", &actual, &expected)
    }

    fn payload_ptr(&mut self, value: &Value, sum_ir: &str) -> Value {
        self.gep(value, sum_ir, "0, 1", "")
    }

    fn sum(&mut self, ty: &Type, variant: VariantId, values: &[(usize, Value)]) -> Value {
        let ir = self.ty(ty);
        let zero = self.zero(&ir);
        let tag = self.int("i32", layout::tag(variant));
        let tagged = self.insert(&zero, 0, &tag);
        if values.is_empty() {
            return tagged;
        }
        let slot = self.spill(&tagged);
        let ptr = self.payload_ptr(&slot, &ir);
        let payload = layout::aggregate(
            layout::fields(self.module.program, ty, variant)
                .iter()
                .map(|ty| self.ty(ty)),
        );
        for (index, value) in values {
            let field = self.gep(&ptr, &payload, &format!("0, {index}"), "");
            self.store(&field, value);
        }
        self.load(&slot, &ir)
    }

    fn payload_field(
        &mut self,
        slot: &Value,
        sum_ty: &Type,
        variant: VariantId,
        index: usize,
    ) -> Value {
        let fields = layout::fields(self.module.program, sum_ty, variant);
        let field = self.payload_field_ptr(slot, sum_ty, variant, index);
        self.load(&field, &self.ty(fields[index]))
    }

    fn payload_field_ptr(
        &mut self,
        slot: &Value,
        sum_ty: &Type,
        variant: VariantId,
        index: usize,
    ) -> Value {
        let payload = layout::aggregate(
            layout::fields(self.module.program, sum_ty, variant)
                .iter()
                .map(|ty| self.ty(ty)),
        );
        let ptr = self.payload_ptr(slot, &self.ty(sum_ty));
        self.gep(&ptr, &payload, &format!("0, {index}"), "")
    }

    fn payload(&mut self, value: &Value, ty: &Type, variant: VariantId) -> Value {
        let slot = self.spill(value);
        self.payload_field(&slot, ty, variant, 0)
    }

    fn literal(&mut self, value: &Constant, ty: &Type) -> Value {
        let ir = self.ty(ty);
        match value {
            Constant::Integer(value) => self.int(&ir, value),
            Constant::Bool(value) => self.boolean(*value),
            Constant::Float(value) => {
                let bits = if *ty == Type::F32 {
                    self.int("i32", (*value as f32).to_bits())
                } else {
                    self.int("i64", value.to_bits())
                };
                self.cast("bitcast", &bits, &ir)
            }
            Constant::Str(value) => {
                let (ptr, len) = self.bytes(value.as_bytes());
                self.view(&ptr, &len)
            }
            Constant::Bytes(value) => {
                let (ptr, len) = self.bytes(value);
                self.view(&ptr, &len)
            }
        }
    }

    fn address(&mut self, expr: &'p CheckedExpr) -> Option<Value> {
        match &expr.kind {
            Expr::Place(place) if expr.acquisition != Some(Acquisition::Move) => self.place(place),
            Expr::Project(base, projection) => {
                if expr.acquisition == Some(Acquisition::Move) {
                    let mut ancestor = base.as_ref();
                    loop {
                        if self.module.drop_id(&ancestor.ty).is_some() {
                            self.partial_drop_limit(expr.span);
                            break;
                        }
                        let Expr::Project(parent, _) = &ancestor.kind else {
                            break;
                        };
                        ancestor = parent;
                    }
                }
                let ptr = self.address(base)?;
                Some(self.project_ptr(ptr, &base.ty, projection, expr.span)?.0)
            }
            _ => {
                let value = self.expr(expr)?;
                let ptr = self.spill(&value);
                self.own_temporary(&ptr, &expr.ty);
                Some(ptr)
            }
        }
    }

    fn place(&mut self, place: &'p CheckedPlace) -> Option<Value> {
        let mut ptr = self.frame.locals[place.root.0].clone();
        if self.frame.local_types[place.root.0].borrowed
            || self.frame.indirect_slots.contains(&place.root)
        {
            ptr = self.load(&ptr, "!llvm.ptr");
        }
        let mut ty = &self.frame.local_types[place.root.0].ty;
        for projection in &place.projections {
            (ptr, ty) = self.project_ptr(ptr, ty, projection, place.span)?;
        }
        Some(ptr)
    }

    fn project_ptr(
        &mut self,
        ptr: Value,
        ty: &'p Type,
        projection: &'p Projection,
        span: Span,
    ) -> Option<(Value, &'p Type)> {
        let (ptr, ty) = match ty {
            Type::ArenaVal(elem) | Type::Pool(PoolKind::PoolView, elem)
                if matches!(projection, Projection::Field(_)) =>
            {
                (self.load(&ptr, "!llvm.ptr"), elem.as_ref())
            }
            _ => (ptr, ty),
        };
        match projection {
            Projection::BoxPayload => self.box_payload_ptr(&ptr, ty),
            Projection::Field(index) => {
                let ptr = self.gep(&ptr, &self.ty(ty), &format!("0, {index}"), "");
                Some((ptr, layout::field(self.module.program, ty, *index)))
            }
            Projection::Column(index, column_ty) => {
                let view = self.table_column(&ptr, ty, *index);
                Some((self.spill(&view), column_ty))
            }
            Projection::Index(index) => {
                let index = self.expr(index)?;
                let (ptr, len, elem) = match ty {
                    Type::Array { elem, len } => (ptr, self.int("i64", len), elem.as_ref()),
                    Type::List(elem) => {
                        let list = self.load(&ptr, layout::LIST);
                        let (ptr, len) = self.view_parts(&list);
                        (ptr, len, elem.as_ref())
                    }
                    Type::Span(elem) | Type::MutSpan(elem) => {
                        let view = self.load(&ptr, VIEW);
                        let (ptr, len) = self.view_parts(&view);
                        (ptr, len, elem.as_ref())
                    }
                    _ => unreachable!("checked index projection"),
                };
                let valid = self.icmp("ult", &index, &len);
                self.require(&valid, span, "index out of bounds");
                Some((self.element_ptr(&ptr, &self.ty(elem), &index), elem))
            }
        }
    }

    fn array_view(&mut self, expr: &'p CheckedExpr, len: u64) -> Option<Value> {
        let ptr = self.address(expr)?;
        let len = self.int("i64", len);
        Some(self.view(&ptr, &len))
    }

    fn prepare_arguments(
        &mut self,
        params: &[CheckedParam],
        args: &'p [CheckedArgument],
    ) -> Option<(Vec<Value>, Vec<Option<usize>>)> {
        // Checked arguments are in evaluation order and carry their ABI parameter index.
        let mut ordered = Vec::with_capacity(args.len());
        let mut owners = Vec::new();
        for arg in args {
            let value = match (&arg.value.ty, arg.acquisition) {
                (Type::Array { .. } | Type::List(_), Acquisition::Span | Acquisition::MutSpan) => {
                    let view = self.sequence(&arg.value)?;
                    if params[arg.parameter].intent == ParamIntent::Mut {
                        self.spill(&view)
                    } else {
                        view
                    }
                }
                (_, Acquisition::Read | Acquisition::Mut) if indirect(&params[arg.parameter]) => {
                    self.address(&arg.value)?
                }
                _ => self.expr(&arg.value)?,
            };
            if arg.acquisition == Acquisition::Move {
                owners.push(self.prepare_owner(&value, &arg.value.ty));
            }
            ordered.push((arg.parameter, value));
        }
        ordered.sort_unstable_by_key(|(parameter, _)| *parameter);
        Some((
            ordered.into_iter().map(|(_, value)| value).collect(),
            owners,
        ))
    }

    fn function_call(
        &mut self,
        id: FnId,
        args: &'p [CheckedArgument],
        expected: &Type,
    ) -> Option<Value> {
        let callee = &self.module.program.functions[id.0];
        if callee.boundary.abi() == crate::checked::CallableAbi::C {
            return self.c_function_call(id, args);
        }
        let (args, owners) = self.prepare_arguments(&callee.params, args)?;
        for owner in owners {
            self.relinquish(owner);
        }
        let ret = callee.call_type();
        let value = self.call(&format!("vero_fn_{}", id.0), &args, &self.ty(&ret));
        let value = self.call_result(value, &ret)?;
        // A generic caller can still have a Result ABI when its concrete
        // traversal witness is known to be infallible.
        if matches!(expected, Type::Result { ok, err } if **ok == ret && **err == Type::Never) {
            Some(self.sum(expected, VariantId::Ok, &[(0, value)]))
        } else if matches!(&ret, Type::Result { ok, err } if **ok == *expected && **err == Type::Never)
        {
            Some(self.payload(&value, &ret, VariantId::Ok))
        } else {
            Some(value)
        }
    }

    fn callable_call(
        &mut self,
        target: &'p CallTarget,
        args: &'p [CheckedArgument],
    ) -> Option<Value> {
        let CallTarget::Callable {
            callee,
            acquisition,
            signature,
            direct,
        } = target
        else {
            unreachable!()
        };
        let ret = &signature.result;
        let value = if let Some(id) = direct {
            let Type::Tuple(fields) = &callee.ty else {
                unreachable!("specialized callable environment")
            };
            let function = &self.module.program.functions[id.0];
            let params = &function.params;
            let consuming = *acquisition == Acquisition::Move;
            let (env, owner) = if consuming {
                let moved = self.expr(callee)?;
                let env = self.spill(&moved);
                let owner = self.own_temporary(&env, &callee.ty);
                (env, owner)
            } else {
                (self.address(callee)?, None)
            };
            let mut operands = self.closure_operands(&env, &callee.ty, *id);
            let (args, owners) = self.prepare_arguments(&params[fields.len()..], args)?;
            operands.extend(args);
            for owner in owners {
                self.relinquish(owner);
            }
            self.relinquish(owner);
            let result = self.call(&format!("vero_fn_{}", id.0), &operands, &self.ty(ret));
            if consuming && *ret != Type::Never {
                // A reusable environment can be passed to a once interface.
                // Its body still borrows the captures; this caller destroys them.
                self.drop_remaining_captures(&env, &callee.ty, *id);
            }
            result
        } else {
            let pointer = self.expr(callee)?;
            if signature.abi == crate::checked::CallableAbi::C {
                return self.c_pointer_call(pointer, signature, args);
            }
            let params: Vec<_> = signature
                .params
                .iter()
                .enumerate()
                .map(|(index, (intent, ty))| CheckedParam {
                    local: crate::checked::LocalId(index),
                    name: String::new(),
                    intent: *intent,
                    regions: Vec::new(),
                    ty: ty.clone(),
                    span: callee.span,
                })
                .collect();
            let (operands, owners) = self.prepare_arguments(&params, args)?;
            for owner in owners {
                self.relinquish(owner);
            }
            self.emit_call(&pointer.name, "!llvm.ptr, ", &operands, &self.ty(ret))
        };
        self.call_result(value, ret)
    }

    fn call_result(&mut self, value: Value, ret: &Type) -> Option<Value> {
        if *ret == Type::Never {
            self.unreachable();
            None
        } else {
            Some(value)
        }
    }

    fn finish_abi(self, symbol: &str, args: &str) {
        assert!(!self.live, "checked function must terminate");
        let result = self.ty(&self.ret);
        let result = abi_type(&result).map_or(String::new(), |ty| format!(" -> {ty}"));
        writeln!(
            self.module.functions,
            "  llvm.func {symbol}({args}){result} {{\n{}{}  }}",
            self.prologue, self.code
        )
        .unwrap();
    }

    fn drop_remaining_captures(&mut self, env: &Value, ty: &Type, id: FnId) {
        let Type::Tuple(fields) = ty else {
            unreachable!("specialized callable environment")
        };
        let function = &self.module.program.functions[id.0];
        for i in (0..fields.len()).rev() {
            let param = &function.params[i];
            if param.intent != ParamIntent::Take && !function.once_captures.contains(&param.local) {
                self.drop_field(env, ty, i);
            }
        }
    }

    fn closure_operands(&mut self, env: &Value, ty: &Type, id: FnId) -> Vec<Value> {
        let Type::Tuple(fields) = ty else {
            unreachable!("specialized callable environment")
        };
        let params = &self.module.program.functions[id.0].params;
        let mut operands = Vec::new();
        for (i, (field, param)) in fields.iter().zip(params).enumerate() {
            let slot = self.gep(env, &self.ty(ty), &format!("0, {i}"), "");
            let address = if *field == Type::CaptureAddress {
                self.load(&slot, "!llvm.ptr")
            } else {
                slot
            };
            operands.push(if indirect(param) {
                address
            } else {
                self.load(&address, &self.ty(&param.ty))
            });
        }
        operands
    }
}

impl<'p> Function<'_, 'p> {
    fn block(&mut self, block: &'p CheckedBlock) -> Option<Value> {
        for statement in &block.statements {
            self.full_expression(|this| this.statement(statement))?;
        }
        let value = match &block.tail {
            Some(tail) => self.full_expression(|this| this.expr(tail))?,
            None => self.unit(),
        };
        self.cleanup(&block.cleanup)?;
        if let Some(exit) = block.exit {
            self.transfer(exit, value);
            None
        } else {
            Some(value)
        }
    }

    fn statement(&mut self, statement: &'p CheckedStmt) -> Option<()> {
        match statement {
            CheckedStmt::Bind {
                pattern,
                value,
                otherwise,
            } => {
                let depth = self.frame.temporaries.len();
                let input = self.pattern_input(value)?;
                let yes = self.label();
                let no = self.label();
                self.pattern(pattern, &input.value, input.borrowed.as_ref(), yes, no);
                if self.begin(no) {
                    self.drop_temporaries(depth);
                    if let Some(otherwise) = otherwise {
                        self.block(otherwise);
                        assert!(!self.live, "checked let-else must diverge");
                    } else {
                        self.unreachable();
                    }
                }
                self.begin(yes).then_some(())?;
                self.commit_pattern(pattern, &input);
            }
            CheckedStmt::Assign { place, op, value } => {
                if self
                    .module
                    .program
                    .partial_initializations
                    .contains(&value.id)
                    && self.frame.live_flags[place.root.0].is_some()
                {
                    self.partial_drop_limit(place.span);
                }
                let rhs = self.expr(value)?;
                let owner = self.prepare_owner(&rhs, &value.ty);
                let ptr = self.place(place)?;
                let value = rhs;
                let value = if let Some(op) = op {
                    let previous = self.load(&ptr, &value.ir);
                    self.binary(*op, &place.ty, &previous, &value, place.span)
                } else {
                    if place.projections.is_empty() && self.frame.live_flags[place.root.0].is_some()
                    {
                        self.drop_local(place.root);
                    } else {
                        self.drop_ptr(&ptr, &place.ty);
                    }
                    value
                };
                self.relinquish(owner);
                self.store(&ptr, &value);
                if place.projections.is_empty() {
                    self.set_local_live(place.root, true);
                }
            }
            CheckedStmt::Defer(id, body) => {
                self.frame.defers.insert(*id, body);
            }
            CheckedStmt::Yield(value) => {
                let Expr::Place(place) = &value.kind else {
                    unreachable!("checked yield must lend a direct place");
                };
                let address = self.full_expression(|this| this.place(place))?;
                self.yield_address(&address);
            }
            CheckedStmt::YieldIfPresent(expr) => {
                let address = self.full_expression(|this| this.expr(expr))?;
                let null = self.zero("!llvm.ptr");
                let hit = self.icmp("ne", &address, &null);
                let lend = self.label();
                let done = self.label();
                self.conditional(&hit, lend, done);
                self.begin(lend);
                self.yield_address(&address);
                self.jump(done);
                self.begin(done);
            }
            CheckedStmt::Expression(expr) => {
                let value = self.expr(expr)?;
                if drop::owns_value(expr) {
                    // Register last, so the discarded result drops before its operand temporaries.
                    self.prepare_owner(&value, &expr.ty);
                }
            }
        }
        Some(())
    }

    fn yield_address(&mut self, address: &Value) {
        let resume = self.label();
        let suspension = self.frame.suspension.as_mut().unwrap();
        let (body, binding_ptr, selector) = (
            suspension.body,
            suspension.binding_ptr.clone(),
            suspension.site_selector.clone(),
        );
        let site = suspension.sites.len();
        suspension.sites.push(resume);
        let site = self.int("i64", site);
        self.store(&selector, &site);
        self.store(&binding_ptr, address);
        self.jump(body);
        // Ordinary caller exits reach this continuation; traps have no edge.
        self.incoming.insert(resume);
        self.begin(resume);
    }

    fn with_projection(
        &mut self,
        accessor: FnId,
        args: &'p [CheckedArgument],
        binding: crate::checked::LocalId,
        body: &'p CheckedBlock,
        otherwise: Option<&'p CheckedExpr>,
    ) -> Option<Value> {
        let function = &self.module.program.functions[accessor.0];
        // Always pass the receiver's address, even when the ordinary ABI
        // would pass this read parameter by value.
        let Expr::Place(receiver) = &args[0].value.kind else {
            unreachable!("checked accessor receiver must be a direct place");
        };
        let receiver = self.place(receiver)?;
        let arg_depth = self.frame.temporaries.len();
        let (arguments, owners) = self.prepare_arguments(&function.params, &args[1..])?;
        for owner in owners {
            self.relinquish(owner);
        }
        let arg_temporaries = arg_depth..self.frame.temporaries.len();
        let select = self.slot("i64");
        let site_selector = self.slot("i64");
        let miss_tag = self.int("i64", 0);
        self.store(&select, &miss_tag);
        let caller_body = self.label();
        let resume = self.label();
        let finished = self.label();
        let binding_ptr = self.frame.locals[binding.0].clone();

        // Separate lexical slots and defer tables, in one native stack frame.
        // The same storage is live from acquisition through resumption.
        let caller = std::mem::take(&mut self.frame);
        // Save pointers as well as by-value arguments in dominating slots:
        // an enclosing accessor's dispatcher may re-enter this activation.
        self.frame.indirect_slots = function
            .params
            .iter()
            .enumerate()
            .filter(|(i, param)| *i == 0 || indirect(param))
            .map(|(_, param)| param.local)
            .collect();
        self.allocate_locals(&function.locals);
        for (param, argument) in function
            .params
            .iter()
            .zip(std::iter::once(receiver).chain(arguments))
        {
            self.store(&self.frame.locals[param.local.0].clone(), &argument);
        }
        for (i, param) in function.params.iter().enumerate() {
            if i == 0 || param.intent != ParamIntent::Take {
                self.frame.live_flags[param.local.0] = None;
            } else {
                self.set_local_live(param.local, true);
            }
        }
        self.frame.suspension = Some(Suspension {
            binding_ptr,
            body: caller_body,
            site_selector,
            sites: Vec::new(),
            finished,
        });
        self.block(&function.body);
        let suspension = self.frame.suspension.take().unwrap();
        self.frame = caller;

        let mut normal_hit = false;
        let mut early = Vec::new();
        if self.begin(caller_body) {
            self.frame.projections.push(ProjectionContinuation {
                binding,
                selector: select.clone(),
                resume,
                arg_temporaries: arg_temporaries.clone(),
                early: Vec::new(),
            });
            if self.block(body).is_some() {
                let normal_tag = self.int("i64", 1);
                self.store(&select, &normal_tag);
                self.jump(resume);
                normal_hit = true;
            }
            early = self.frame.projections.pop().unwrap().early;
        }
        if self.begin(resume) {
            let (last, sites) = suspension.sites.split_last().unwrap();
            let site = self.load(&suspension.site_selector, "i64");
            for (i, &destination) in sites.iter().enumerate() {
                let next = self.label();
                let expected = self.int("i64", i);
                let matches = self.icmp("eq", &site, &expected);
                self.conditional(&matches, destination, next);
                self.begin(next);
            }
            self.jump(*last);
        }

        // Arrival here means the activation has already finished cleaning up.
        // An unyielded activation uses tag 0, fallthrough uses 1, and all
        // transfers use distinct tags routed to their own static continuation.
        if !self.begin(finished) {
            return None;
        }
        let tag = self.load(&select, "i64");
        for (i, destination) in early.into_iter().enumerate() {
            let next = self.label();
            let expected = self.int("i64", i + 2);
            let matches = self.icmp("eq", &tag, &expected);
            self.conditional(&matches, destination, next);
            self.begin(next);
        }
        self.drop_temporary_range(arg_temporaries);
        if normal_hit {
            let hit = self.label();
            let miss = self.label();
            let zero = self.int("i64", 0);
            let did_miss = self.icmp("eq", &tag, &zero);
            self.conditional(&did_miss, miss, hit);
            self.begin(miss);
            if otherwise.is_none_or(|expr| self.full_expression(|this| this.expr(expr)).is_some()) {
                self.jump(hit);
            }
            self.begin(hit);
            Some(self.unit())
        } else {
            if let Some(otherwise) = otherwise {
                self.full_expression(|this| this.expr(otherwise))?;
            }
            Some(self.unit())
        }
    }

    fn cleanup(&mut self, steps: &[CleanupStep]) -> Option<()> {
        for step in steps {
            match step {
                // Outgoing values are already acquired. Abandoned expression
                // owners were destroyed before entering lexical cleanup.
                CleanupStep::ProtectOutgoing | CleanupStep::ReleaseArgument(_) => {}
                CleanupStep::DropInitialized(local) => self.drop_local(*local),
                CleanupStep::DrainScope(local) => self.drain_scope(*local),
                CleanupStep::EndCancelContext(id) => self.end_cancel_context(*id),
                CleanupStep::ReleaseGuardInput(id) => {
                    if let Some(range) = self.frame.guard_inputs.get(id).cloned() {
                        self.drop_temporary_range(range);
                    }
                }
                CleanupStep::RunDefer(id) => {
                    let body = self.frame.defers[id];
                    self.full_expression(|this| this.expr(body))?;
                }
                CleanupStep::ResumeAccessor(binding) => {
                    let destination = self.label();
                    let projection = self
                        .frame
                        .projections
                        .iter_mut()
                        .rev()
                        .find(|projection| projection.binding == *binding)
                        .expect("checked cleanup refers to an active projection");
                    projection.early.push(destination);
                    let selector = projection.selector.clone();
                    let resume = projection.resume;
                    let arg_temporaries = projection.arg_temporaries.clone();
                    let index = projection.early.len() + 1;
                    let index = self.int("i64", index);
                    self.store(&selector, &index);
                    self.jump(resume);
                    self.incoming.insert(destination);
                    self.begin(destination);
                    self.drop_temporary_range(arg_temporaries);
                }
            }
        }
        Some(())
    }

    fn cleanup_transfer(&mut self, steps: &[CleanupStep], exit: Exit, value: Value) {
        // An exit payload is evaluated before all cleanup. A resumed accessor
        // joins several exits, so an SSA value from one exit cannot dominate
        // its continuation. Save it in a per-exit stack slot across the join.
        let saved = (abi_type(&value.ir).is_some()
            && steps
                .iter()
                .any(|s| matches!(s, CleanupStep::ResumeAccessor(_))))
        .then(|| self.spill(&value));
        let depth = match exit {
            Exit::Break(id) | Exit::Continue(id) => self.frame.loops[&id].temporary_depth,
            _ => 0,
        };
        // Cancellation is a prelude to the entire crossed cleanup, not a
        // side effect of individual drains. The checked steps are inner-first.
        for step in steps {
            if let CleanupStep::DrainScope(registrar) = step {
                self.cancel_scope(*registrar);
            }
        }
        self.drop_abandoned_temporaries(depth);
        if self.cleanup(steps).is_some() {
            let payload = saved.map_or_else(|| value.clone(), |ptr| self.load(&ptr, &value.ir));
            self.transfer(exit, payload);
        }
    }

    fn transfer(&mut self, exit: Exit, value: Value) {
        match exit {
            Exit::Return => {
                if let Some(suspension) = &self.frame.suspension {
                    self.jump(suspension.finished);
                } else {
                    self.ret(&value);
                }
            }
            Exit::ReturnOk | Exit::ReturnErr | Exit::Fail | Exit::ReturnNone => {
                let (variant, payload) = match exit {
                    Exit::ReturnOk => (VariantId::Ok, vec![(0, value)]),
                    Exit::ReturnNone => (VariantId::None, vec![]),
                    _ => (VariantId::Err, vec![(0, value)]),
                };
                let result = self.sum(&self.ret.clone(), variant, &payload);
                self.ret(&result);
            }
            Exit::Break(id) => {
                let destination = self.frame.loops[&id].clone();
                if let Some(result) = &destination.result {
                    self.store(result, &value);
                }
                self.jump(destination.end);
            }
            Exit::Continue(id) => self.jump(self.frame.loops[&id].next),
        }
    }

    fn expr(&mut self, expr: &'p CheckedExpr) -> Option<Value> {
        let ty = &expr.ty;
        let ir = self.ty(ty);
        let span = expr.span;
        let value = match &expr.kind {
            Expr::Literal(value) => self.literal(value, ty),
            Expr::Const(id) => self.literal(&self.module.program.consts[id.0].value, ty),
            Expr::Place(place) => {
                let ptr = self.place(place)?;
                if expr.acquisition == Some(Acquisition::Move) {
                    if place.projections.is_empty() {
                        self.set_local_live(place.root, false);
                    } else if self
                        .module
                        .drop_id(&self.frame.local_types[place.root.0].ty)
                        .is_some()
                    {
                        self.partial_drop_limit(expr.span);
                    }
                }
                self.load(&ptr, &ir)
            }
            Expr::Block(block) | Expr::Traversal(block) => return self.block(block),
            Expr::Scope {
                registrar,
                deadline,
                body,
            } => return self.scope_body(expr.id, *registrar, deadline.as_deref(), body),
            Expr::Spawn {
                registrar,
                task,
                direct,
            } => return self.spawn(registrar, task, *direct, ty),
            Expr::Tuple(items) | Expr::Array(items) => {
                let mut aggregate = self.zero(&ir);
                let mut owners = Vec::new();
                for (index, item) in items.iter().enumerate() {
                    let value = self.expr(item)?;
                    owners.push(self.prepare_owner(&value, &item.ty));
                    aggregate = self.insert(&aggregate, index, &value);
                }
                for owner in owners {
                    self.relinquish(owner);
                }
                aggregate
            }
            Expr::Repeat(item, len) => {
                let value = self.expr(item)?;
                if *len == 0 {
                    self.prepare_owner(&value, &item.ty);
                }
                let item = value;
                let count = self.int("i64", len);
                let result = self.slot(&ir);
                self.counted(&count, |this, index| {
                    let ptr = this.element_ptr(&result, &item.ir, &index);
                    this.store(&ptr, &item);
                });
                self.load(&result, &ir)
            }
            Expr::Record(_, items) => {
                let mut aggregate = self.zero(&ir);
                let mut owners = Vec::new();
                for (index, item) in items {
                    let value = self.expr(item)?;
                    owners.push(self.prepare_owner(&value, &item.ty));
                    aggregate = self.insert(&aggregate, *index, &value);
                }
                for owner in owners {
                    self.relinquish(owner);
                }
                aggregate
            }
            Expr::Variant(variant, fields) => {
                let mut payload = Vec::with_capacity(fields.len());
                let mut owners = Vec::new();
                for (index, field) in fields {
                    let value = self.expr(field)?;
                    owners.push(self.prepare_owner(&value, &field.ty));
                    payload.push((*index, value));
                }
                for owner in owners {
                    self.relinquish(owner);
                }
                self.sum(ty, *variant, &payload)
            }
            Expr::Project(..) => {
                let ptr = self.address(expr)?;
                self.load(&ptr, &ir)
            }
            Expr::Call(CallTarget::Function(id, _), args) => {
                return self.function_call(*id, args, ty);
            }
            Expr::Call(target @ CallTarget::Callable { .. }, args) => {
                return self.callable_call(target, args);
            }
            Expr::FunctionAddress(id, _) => self.function_address(*id),
            Expr::Closure(captures) => {
                let mut env = self.zero(&ir);
                let mut owners = Vec::new();
                for (i, capture) in captures.iter().enumerate() {
                    let field = if matches!(capture.formation, Acquisition::Read | Acquisition::Mut)
                    {
                        self.address(&capture.value)?
                    } else {
                        let value = self.expr(&capture.value)?;
                        owners.push(self.prepare_owner(&value, &capture.value.ty));
                        value
                    };
                    env = self.insert(&env, i, &field);
                }
                for owner in owners {
                    self.relinquish(owner);
                }
                env
            }
            Expr::Call(
                CallTarget::DynMethod {
                    slot,
                    params,
                    strip_never_error,
                    ..
                },
                args,
            ) => {
                return self.dyn_call(*slot, params, args, ty, *strip_never_error);
            }
            Expr::Call(CallTarget::Erase(target), args) => return self.erase(target, &args[0], ty),
            Expr::Call(CallTarget::TraitMethod { .. }, _) => {
                unreachable!("trait calls must be monomorphized before MLIR")
            }
            Expr::Call(CallTarget::Builtin(op), args) => return self.builtin(op, args, ty, span),
            Expr::Unary(op, operand) => {
                let value = self.expr(operand)?;
                self.unary(*op, &operand.ty, &value, span)
            }
            Expr::Binary(op @ (BinaryOp::And | BinaryOp::Or), left, right) => {
                let left = self.expr(left)?;
                return self.choose(
                    &left,
                    "i1",
                    |this| {
                        if *op == BinaryOp::And {
                            this.expr(right)
                        } else {
                            Some(left.clone())
                        }
                    },
                    |this| {
                        if *op == BinaryOp::Or {
                            this.expr(right)
                        } else {
                            Some(left.clone())
                        }
                    },
                );
            }
            Expr::Binary(op, left, right) => {
                let lhs = self.expr(left)?;
                if drop::owns_value(left) {
                    self.prepare_owner(&lhs, &left.ty);
                }
                let rhs = self.expr(right)?;
                if drop::owns_value(right) {
                    self.prepare_owner(&rhs, &right.ty);
                }
                self.binary(*op, &left.ty, &lhs, &rhs, span)
            }
            Expr::Range {
                inclusive,
                start,
                end,
            } => {
                let start = match start {
                    Some(start) => self.expr(start)?,
                    None => self.int("i64", 0),
                };
                let stop = match end {
                    Some(end) => self.expr(end)?,
                    None => self.int("i64", 0),
                };
                let value = self.zero(RANGE);
                let value = self.insert(&value, 0, &start);
                let value = self.insert(&value, 1, &stop);
                let closed = self.boolean(*inclusive);
                let value = self.insert(&value, 2, &closed);
                let open = self.boolean(end.is_none());
                self.insert(&value, 3, &open)
            }
            Expr::Propagate {
                value,
                failure,
                cleanup,
            } => {
                let sum = self.expr(value)?;
                let (good, bad) = match value.ty {
                    Type::Option(_) => (VariantId::Some, VariantId::None),
                    _ => (VariantId::Ok, VariantId::Err),
                };
                if let Some(exit) = failure {
                    let success = self.label();
                    let fail = self.label();
                    let valid = self.tag_is(&sum, good);
                    self.conditional(&valid, success, fail);
                    self.begin(fail);
                    let payload = if bad == VariantId::None {
                        self.unit()
                    } else {
                        self.payload(&sum, &value.ty, bad)
                    };
                    self.cleanup_transfer(cleanup, *exit, payload);
                    self.begin(success);
                }
                self.payload(&sum, &value.ty, good)
            }
            Expr::Catch(value, handler) => {
                let depth = self.frame.temporaries.len();
                let sum = self.pattern_input(value)?;
                let success = self.tag_is(&sum.value, VariantId::Ok);
                return self.choose(
                    &success,
                    &ir,
                    |this| {
                        this.relinquish(sum.temporary);
                        Some(this.payload(&sum.value, &value.ty, VariantId::Ok))
                    },
                    |this| {
                        this.relinquish(sum.temporary);
                        this.drop_temporaries(depth);
                        let error = this.payload(&sum.value, &value.ty, VariantId::Err);
                        let borrowed = sum
                            .borrowed
                            .as_ref()
                            .map(|ptr| this.payload_field_ptr(ptr, &value.ty, VariantId::Err, 0));
                        let input = this.make_pattern_input(
                            error,
                            borrowed,
                            &handler.pattern.ty,
                            drop::owns_value(value),
                        );
                        this.arms(&input, std::slice::from_ref(handler.as_ref()), None, &ir)
                    },
                );
            }
            Expr::Coalesce(left, right) => {
                let sum = self.expr(left)?;
                let exists = self.tag_is(&sum, VariantId::Some);
                return self.choose(
                    &exists,
                    &ir,
                    |this| Some(this.payload(&sum, &left.ty, VariantId::Some)),
                    |this| this.expr(right),
                );
            }
            Expr::If(condition, body, otherwise, cleanup) => {
                let yes = self.label();
                let no = self.label();
                self.condition(condition, yes, no)?;
                return self.join(
                    yes,
                    no,
                    &ir,
                    |this| {
                        let output = this.block(body)?;
                        this.cleanup(cleanup)?;
                        Some(output)
                    },
                    |this| match otherwise {
                        Some(otherwise) => this.expr(otherwise),
                        None => Some(this.unit()),
                    },
                );
            }
            Expr::WithProjection {
                accessor,
                args,
                binding,
                body,
                otherwise,
                ..
            } => {
                return self.with_projection(*accessor, args, *binding, body, otherwise.as_deref());
            }
            Expr::Match(value, arms) => {
                let depth = self.frame.temporaries.len();
                let input = self.pattern_input(value)?;
                return self.arms(
                    &input,
                    arms,
                    Some((value.id, depth..self.frame.temporaries.len())),
                    &ir,
                );
            }
            Expr::Loop(id, head, body, cleanup) => {
                return self.iteration(*id, head, body, cleanup, &ir);
            }
            Expr::Transfer {
                exit,
                value,
                cleanup,
            } => {
                let payload = match value {
                    Some(value) => self.expr(value)?,
                    None => self.unit(),
                };
                self.cleanup_transfer(cleanup, *exit, payload);
                return None;
            }
        };
        Some(value)
    }

    fn choose(
        &mut self,
        condition: &Value,
        ir: &str,
        left: impl FnOnce(&mut Self) -> Option<Value>,
        right: impl FnOnce(&mut Self) -> Option<Value>,
    ) -> Option<Value> {
        let yes = self.label();
        let no = self.label();
        self.conditional(condition, yes, no);
        self.join(yes, no, ir, left, right)
    }

    fn join(
        &mut self,
        yes: usize,
        no: usize,
        ir: &str,
        left: impl FnOnce(&mut Self) -> Option<Value>,
        right: impl FnOnce(&mut Self) -> Option<Value>,
    ) -> Option<Value> {
        let end = self.label();
        let dest = self.slot(ir);
        if self.begin(yes)
            && let Some(value) = left(self)
        {
            self.store(&dest, &value);
            self.jump(end);
        }
        if self.begin(no)
            && let Some(value) = right(self)
        {
            self.store(&dest, &value);
            self.jump(end);
        }
        self.begin(end).then(|| self.load(&dest, ir))
    }

    fn condition(&mut self, condition: &'p CheckedCondition, yes: usize, no: usize) -> Option<()> {
        match condition {
            CheckedCondition::Value(expr) => {
                let value = self.full_expression(|this| this.expr(expr))?;
                self.conditional(&value, yes, no);
            }
            CheckedCondition::Let(pattern, expr) => {
                let depth = self.frame.temporaries.len();
                let input = self.pattern_input(expr);
                if let Some(input) = &input {
                    let hit = self.label();
                    let miss = self.label();
                    self.pattern(pattern, &input.value, input.borrowed.as_ref(), hit, miss);
                    if self.begin(hit) {
                        self.commit_pattern(pattern, input);
                        self.drop_temporaries(depth);
                        self.jump(yes);
                    }
                    if self.begin(miss) {
                        self.drop_temporaries(depth);
                        self.jump(no);
                    }
                }
                self.frame.temporaries.truncate(depth);
                input?;
            }
        }
        Some(())
    }

    fn pattern_input(&mut self, expr: &'p CheckedExpr) -> Option<PatternInput> {
        let (value, borrowed) = if expr.acquisition == Some(Acquisition::MatchRead) {
            let ptr = self.address(expr)?;
            (self.load(&ptr, &self.ty(&expr.ty)), Some(ptr))
        } else {
            (self.expr(expr)?, None)
        };
        Some(self.make_pattern_input(value, borrowed, &expr.ty, drop::owns_value(expr)))
    }

    fn pattern(
        &mut self,
        pattern: &'p CheckedPattern,
        value: &Value,
        address: Option<&Value>,
        yes: usize,
        no: usize,
    ) {
        match &pattern.kind {
            Pattern::Wildcard => self.jump(yes),
            Pattern::Bind(local) => {
                let binding = if self.frame.local_types[local.0].borrowed {
                    address.expect("checked borrowed pattern has a backing place")
                } else {
                    value
                };
                self.store(&self.frame.locals[local.0].clone(), binding);
                self.jump(yes);
            }
            Pattern::Literal(literal) => {
                let literal = self.literal(literal, &pattern.ty);
                let equals = self.binary(BinaryOp::Eq, &pattern.ty, value, &literal, pattern.span);
                self.conditional(&equals, yes, no);
            }
            Pattern::Variant(variant, fields) => {
                let matches = self.tag_is(value, *variant);
                let active = self.label();
                self.conditional(&matches, active, no);
                self.begin(active);
                let slot = self.spill(value);
                self.pattern_fields(
                    fields.iter().map(|(i, p)| (*i, p)),
                    yes,
                    no,
                    |this, index, _| {
                        let field = this.payload_field(&slot, &pattern.ty, *variant, index);
                        let address = address
                            .map(|ptr| this.payload_field_ptr(ptr, &pattern.ty, *variant, index));
                        (field, address)
                    },
                );
            }
            Pattern::Tuple(fields) => {
                self.pattern_fields(fields.iter().enumerate(), yes, no, |this, index, ty| {
                    let field = this.extract(value, index, &this.ty(ty));
                    let address =
                        address.map(|ptr| this.gep(ptr, &value.ir, &format!("0, {index}"), ""));
                    (field, address)
                });
            }
            Pattern::Record(_, fields) => {
                self.pattern_fields(
                    fields.iter().map(|(i, p)| (*i, p)),
                    yes,
                    no,
                    |this, index, ty| {
                        let field = this.extract(value, index, &this.ty(ty));
                        let address =
                            address.map(|ptr| this.gep(ptr, &value.ir, &format!("0, {index}"), ""));
                        (field, address)
                    },
                );
            }
        }
    }

    fn pattern_fields(
        &mut self,
        fields: impl Iterator<Item = (usize, &'p CheckedPattern)>,
        yes: usize,
        no: usize,
        field: impl Fn(&mut Self, usize, &Type) -> (Value, Option<Value>),
    ) {
        for (index, pattern) in fields {
            let (value, address) = field(self, index, &pattern.ty);
            let next = self.label();
            self.pattern(pattern, &value, address.as_ref(), next, no);
            self.begin(next);
        }
        self.jump(yes);
    }

    fn arms(
        &mut self,
        input: &PatternInput,
        arms: &'p [CheckedArm],
        guard_input: Option<(ExprId, std::ops::Range<usize>)>,
        ir: &str,
    ) -> Option<Value> {
        let end = self.label();
        let dest = self.slot(ir);
        for arm in arms {
            let yes = self.label();
            let no = self.label();
            self.pattern(&arm.pattern, &input.value, input.borrowed.as_ref(), yes, no);
            if self.begin(yes) {
                if let Some(guard) = &arm.guard {
                    let (id, range) = guard_input.clone().expect("guard belongs to a match");
                    self.frame.guard_inputs.insert(id, range);
                    let guard = self.full_expression(|this| this.expr(guard));
                    self.frame.guard_inputs.remove(&id);
                    if let Some(guard) = guard {
                        let body = self.label();
                        self.conditional(&guard, body, no);
                        self.begin(body);
                    }
                }
                if self.live {
                    self.commit_pattern(&arm.pattern, input);
                    if let Some(result) = self.full_expression(|this| this.expr(&arm.body))
                        && self.cleanup(&arm.cleanup).is_some()
                    {
                        self.store(&dest, &result);
                        self.jump(end);
                    }
                }
            }
            if !self.begin(no) {
                break;
            }
        }
        if self.live {
            self.unreachable();
        }
        self.begin(end).then(|| self.load(&dest, ir))
    }

    fn counted(&mut self, count: &Value, body: impl FnOnce(&mut Self, Value)) {
        self.counted_until(count, |this, index, _| body(this, index));
    }

    fn counted_until(&mut self, count: &Value, body: impl FnOnce(&mut Self, Value, usize)) {
        let counter = self.slot("i64");
        let zero = self.int("i64", 0);
        self.store(&counter, &zero);
        let head = self.label();
        let step = self.label();
        let end = self.label();
        self.jump(head);
        self.begin(head);
        let index = self.load(&counter, "i64");
        let valid = self.icmp("ult", &index, count);
        self.conditional(&valid, step, end);
        self.begin(step);
        body(self, index.clone(), end);
        if self.live {
            let one = self.int("i64", 1);
            let next = self.op("add", &index, &one);
            self.store(&counter, &next);
            self.jump(head);
        }
        self.begin(end);
    }

    fn iteration(
        &mut self,
        id: LoopId,
        head: &'p CheckedLoopHead,
        body: &'p CheckedBlock,
        cleanup: &[CleanupStep],
        ir: &str,
    ) -> Option<Value> {
        let start = self.label();
        let enter = self.label();
        let end = self.label();
        let advance = if matches!(head, CheckedLoopHead::For(..)) {
            self.label()
        } else {
            start
        };
        let result = self.slot(ir);
        let unit = self.unit();
        if ir == UNIT {
            self.store(&result, &unit);
        }
        let range = if let CheckedLoopHead::For(_, expr) = head {
            let value = self.full_expression(|this| this.expr(expr))?;
            let first = self.extract(&value, 0, "i64");
            let cursor = self.spill(&first);
            // A suspended activation can re-enter the loop body through the
            // site dispatcher rather than through the range's SSA definition.
            let saved = self.frame.suspension.is_some().then(|| self.spill(&value));
            Some((cursor, value, saved, expr.span))
        } else {
            None
        };
        self.frame.loops.insert(
            id,
            LoopTarget {
                next: advance,
                end,
                result: (ir != UNIT).then(|| result.clone()),
                temporary_depth: self.frame.temporaries.len(),
            },
        );
        self.jump(start);
        self.begin(start);
        match head {
            CheckedLoopHead::Loop => self.jump(enter),
            CheckedLoopHead::While(condition) => {
                self.condition(condition, enter, end);
            }
            CheckedLoopHead::For(pattern, _) => {
                let (cursor, range, saved, _) = range.as_ref().unwrap();
                let range = saved
                    .as_ref()
                    .map_or_else(|| range.clone(), |ptr| self.load(ptr, RANGE));
                let bound = self.extract(&range, 1, "i64");
                let inclusive = self.extract(&range, 2, "i1");
                let open = self.extract(&range, 3, "i1");
                let index = self.load(cursor, "i64");
                let before = self.icmp("slt", &index, &bound);
                let at = self.icmp("eq", &index, &bound);
                let last = self.op("and", &inclusive, &at);
                let bounded = self.op("or", &before, &last);
                let valid = self.op("or", &open, &bounded);
                let bind = self.label();
                self.conditional(&valid, bind, end);
                self.begin(bind);
                self.pattern(pattern, &index, None, enter, end);
            }
        }
        if self.begin(enter) && self.block(body).is_some() && self.cleanup(cleanup).is_some() {
            self.jump(advance);
        }
        if let Some((cursor, range, saved, span)) = range
            && self.begin(advance)
        {
            let range = saved.map_or(range, |ptr| self.load(&ptr, RANGE));
            let bound = self.extract(&range, 1, "i64");
            let inclusive = self.extract(&range, 2, "i1");
            let open = self.extract(&range, 3, "i1");
            let index = self.load(&cursor, "i64");
            let at = self.icmp("eq", &index, &bound);
            let last = self.op("and", &inclusive, &at);
            let closed = self.invert(&open);
            let done = self.op("and", &last, &closed);
            let increment = self.label();
            self.conditional(&done, end, increment);
            self.begin(increment);
            let one = self.int("i64", 1);
            let next = self.binary(BinaryOp::Add, &Type::Int, &index, &one, span);
            self.store(&cursor, &next);
            self.jump(start);
        }
        self.frame.loops.remove(&id);
        self.begin(end).then(|| self.load(&result, ir))
    }

    fn full_expression<T>(&mut self, lower: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        let depth = self.frame.temporaries.len();
        let result = lower(self);
        if result.is_some() {
            self.drop_temporaries(depth);
        }
        self.frame.temporaries.truncate(depth);
        result
    }

    fn make_pattern_input(
        &mut self,
        value: Value,
        borrowed: Option<Value>,
        ty: &Type,
        owns_value: bool,
    ) -> PatternInput {
        let owned = (owns_value && self.module.drop_id(ty).is_some()).then(|| self.spill(&value));
        let temporary = owned.as_ref().and_then(|ptr| self.own_temporary(ptr, ty));
        PatternInput {
            value,
            borrowed,
            owned,
            temporary,
        }
    }

    fn commit_pattern(&mut self, pattern: &CheckedPattern, input: &PatternInput) {
        self.relinquish(input.temporary);
        self.finish_pattern(pattern, input.owned.as_ref());
    }
}
